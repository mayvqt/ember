# Ember

Lightweight temperature monitor for Linux. Your CPU or GPU temperature sits in
the system tray, a click opens a window with everything else, and you can cap
your GPU's power to run cooler and quieter. Made for KDE Plasma and MangoWM on
Arch; any bar with a StatusNotifierItem tray should work.

- AMD and Intel CPUs; NVIDIA, AMD and Intel GPUs; drives and motherboard
- GPU power draw, clock and fan speed
- Notifications when something stays hot
- A power limit slider, and a max temp that scales power to stay below it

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
you lowered the power, so your card gets its default limit back.

## GPU power

Max power caps the card, up to the most its maker allows. The notch, and Full,
are the card's default; Quiet is 85% of it and Cool is 70%.

Max temp moves the limit for you. Above the temperature you choose it lowers the
power by 1% to 5% every three seconds, faster the hotter the card is, and raises
it again once the card is 5 °C below. The slider then has two ends: the most
power to use, and the least to go down to.

- Each card has its own lowest limit. Many recent Radeons allow only about 10%
  below default.
- Many laptop GPUs have a fixed limit. Ember then shows readings only.
- Intel's integrated graphics share the CPU's temperature and show only a clock.
  Arc temperatures need a recent kernel.
- AMD and Intel GPUs follow the kernel's documented interface but have not been
  tried on real cards yet. Reports are welcome.
- A GPU that hybrid graphics has powered down is shown as asleep and left
  alone, because reading it would wake it.

Setting a limit needs root, so a small system service, `emberd`, does that part.
It starts when Ember first asks for it and accepts changes only from whoever is
logged in at the PC; anyone else needs an administrator's password. Until you
change the power or turn on max temp, it leaves the card alone.

## Development

`scripts/check` runs everything CI does. `cargo run -p ember -- status` prints
the readings once, which is also useful in a bug report. The power controls need
the installed package, since D-Bus and polkit only trust files in `/usr`.

## Licence

BSD-2-Clause. The window includes the [Inter](https://rsms.me/inter/) typeface
under the SIL Open Font License.
