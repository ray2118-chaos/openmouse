# OpenMouse

A lightweight, open-source gaming mouse configuration app built in Rust.

![OpenMouse](docs/screenshot.png)

## Features

- Button remapping, macros, media keys & onboard profiles
- RGB lighting effects, live preview & sound-reactive lighting
- DPI stages, polling rate & pointer/scroll speed controls
- Low-RAM system tray mode

## Currently Supported Mice

- **Ant Esports GM320**

## Install

### Windows
Download **[OpenMouse-Setup.exe](https://github.com/ray2118-chaos/openmouse/releases/latest/download/OpenMouse-Setup.exe)** from **[Releases](https://github.com/ray2118-chaos/openmouse/releases)** and run it.

### Linux
Download the `.deb`, `.rpm`, `.tar.gz`, or `.AppImage` from **[Releases](https://github.com/ray2118-chaos/openmouse/releases)**, or build from source with `cargo build --release -p mouse-app`.

- **`.deb` / `.rpm` packages** automatically install the USB udev rules (`/usr/lib/udev/rules.d/60-openmouse.rules`).
- **Tarball**: extract and run `./install.sh` to install the desktop entry and udev rules.
- **AppImage / running from source**: if you see a `/dev/hidraw*` permission denied error, click **Fix USB Permissions** inside the app or install [packaging/linux/60-openmouse.rules](packaging/linux/60-openmouse.rules) to `/etc/udev/rules.d/60-openmouse.rules` and run:
  ```sh
  sudo udevadm control --reload-rules && sudo udevadm trigger --subsystem-match=hidraw --subsystem-match=usb
  ```

## Credits

Thanks to **[Better GM320](https://github.com/arnavmadaan/better-gm320)** by [arnavmadaan](https://github.com/arnavmadaan) (design inspiration), **[OpenRGB](https://gitlab.com/CalcProgrammer1/OpenRGB)** by [CalcProgrammer1](https://gitlab.com/CalcProgrammer1) (Instant mouse protocol research), and the open-source Rust / font libraries used to build this app.

*Unofficial project, not affiliated with any mouse manufacturer.*
