# Ember

Lightweight temperature monitor for Linux. Your CPU or GPU temperature sits in
the system tray, a click opens a window with everything else, and you can cap
your GPU's power and set its fans to run cooler and quieter. Made for KDE Plasma and MangoWM on
Arch; any bar with a StatusNotifierItem tray should work.

- AMD and Intel CPUs; NVIDIA, AMD and Intel GPUs; drives and motherboard
- GPU power draw, clock and fan speed
- Notifications when something stays hot
- A power limit slider, and a max temp that scales power to stay below it
- GPU fans at a fixed speed or along a curve you draw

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
you changed the power or the fans, so your card gets its own settings back.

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

## GPU fans

Auto leaves the fans to the card. Fixed holds one speed. Curve sets the speed by
temperature through five points you drag.

- NVIDIA cards and Radeons up to the RX 6000 series take one speed at a time, so
  `emberd` follows the curve for them every three seconds, slowing the fans
  only once the card is 5 °C cooler so that they do not hunt. From the hottest
  the card says it should run, or 90 °C if it does not say, it runs them at
  full speed whatever you chose; a Radeon's hotspot reaching its own limit does
  the same. Stopping the service hands the fans
  back to the card, and systemd restarts a service that hangs within 15 seconds.
- NVIDIA cards have a slowest speed, often 30%, and anything lower becomes
  that. On some cards it stops the fans, and speeds just above it make them
  stall and restart. Slowest steady speed is the fix: slower speeds are raised
  to it, while a curve's zero still stops fans that can stop. Find it for me
  steps the fans down from 60% for about a minute to see where they stop
  holding a speed, and will not start on a card at 70 °C or more.
- RX 7000 and newer Radeons take only a curve, which the card follows itself, by
  its hotspot temperature rather than the cooler one in Ember's gauge. They need
  `amdgpu.ppfeaturemask=0xffffffff` on the kernel command line; without it Ember
  shows their fan speed only.
- Intel cards and most laptops run their own fans.
- Radeon fans, like their power limits, have not been tried on real cards yet.

## The system service

Changing power or fans needs root, so a small system service, `emberd`, does
that part. It starts when Ember first asks for it and accepts changes only from
whoever is logged in at the PC; anyone else needs an administrator's password.
Until you change something, it leaves the card alone.

## Development

`scripts/check` runs everything CI does. `cargo run -p ember -- status` prints
the readings once, which is also useful in a bug report. The power and fan
controls need the installed package, since D-Bus and polkit only trust files in
`/usr`.

## Licence

BSD-2-Clause. The window includes the [Inter](https://rsms.me/inter/) typeface
under the SIL Open Font License.
