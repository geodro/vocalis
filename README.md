# 🎙️ Vocalis

### Broadcast‑radio voice for your microphone, on Linux, Windows and macOS

Point it at your microphone and it publishes a second, **processed** one that every
app can record from — denoised, gated, compressed, de‑essed, EQ'd and limited. Hear yourself
while you turn the knobs, then close the window: it keeps working from the tray.

![PipeWire](https://img.shields.io/badge/PipeWire-native-1d99f3)
![GPUI](https://img.shields.io/badge/UI-GPUI-4a86cf)
![Rust](https://img.shields.io/badge/Rust-2024-000000?logo=rust&logoColor=white)
![Flatpak](https://img.shields.io/badge/Flatpak-ready-4a90d9?logo=flatpak&logoColor=white)
![No plug-in packs](https://img.shields.io/badge/LADSPA%2FLV2-not%20required-2ea043)
![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPLv3-yellow)

[![Flatpak](https://github.com/geodro/vocalis/actions/workflows/flatpak.yml/badge.svg)](https://github.com/geodro/vocalis/actions/workflows/flatpak.yml)

![Vocalis](data/screenshots/main.png)

---

## ✨ What it does

- 🎚️ **A second microphone, not a setting.** Vocalis publishes a real
  `Audio/Source` named **Vocalis (processed mic)**. Discord, OBS, Zoom, your browser
  — anything that lists microphones lists this one, and picks up the processing with
  no per‑app configuration.
- 🎧 **Hear yourself while you tune.** The monitor tap sits *after* the limiter and
  the output gain, so what lands in your headphones is byte‑for‑byte what the other
  side receives. **Monitor level** changes your playback only; it never touches the
  signal apps record.
- 🤫 **Noise suppression.** RNNoise removes steady background noise (fans,
  hum, keyboard clatter between words) while you talk, which a gate cannot do.
  Off by default; *Amount* mixes it with the untouched signal.
- 🚪 **Noise gate.** Threshold, range, attack, hold and release, with hysteresis and
  a hold timer so the tail of a word never gets chopped.
- 🎛️ **Compressor.** Soft knee, ratio, attack, release and make‑up gain — the part
  that makes a voice sound *close* instead of merely loud.
- 🐍 **De‑esser that doesn't dull you.** It splits the band, ducks only the sibilance
  and adds the rest back untouched: `low + gain × high`, which reconstructs the input
  exactly at 0 dB of reduction, so at rest it is audibly transparent.
- 🎼 **Three‑band EQ.** Low shelf, parametric mid with adjustable Q, high shelf.
- 🧱 **Peak limiter.** Adjustable ceiling, so a laugh or a slammed desk never clips
  the stream.
- 🧩 **No plug‑in packs.** Every filter is implemented inside Vocalis. It does not
  load LADSPA, LV2 or Calf/LSP bundles, and there is no second audio daemon: the only
  thing underneath it is the PipeWire you already run.
- 🎨 **Presets that tell you where you are.** The header button always names the
  preset in effect — or `Custom` the moment you move a knob. Open it and the active
  one is ticked, `Broadcast` is labelled **Default**. Monitoring, the master
  switch and the input/output gains are your rig, not the preset, so loading one
  never silences your headphones or undoes your mic calibration.
- 📊 **Live meters.** Input and output levels plus per‑stage gain reduction for the
  gate, the compressor and the de‑esser, so you can see *which* stage is working.
- 🖥️ **Monochrome tray icon.** Closing the window hides it — the processed mic keeps
  running. The tray toggles processing and monitoring, reopens the window, and quits.
- 🚀 **Start with the system.** One switch and Vocalis launches `--hidden` at login:
  it is in the tray with the mic already processed, no window in your face. Under
  Flatpak this goes through the desktop's background portal, so your desktop asks
  you once and stays in charge of the permission.
- 🔒 **Exactly one instance.** Launching it again re‑presents the existing window
  instead of publishing a second virtual microphone.
- 📦 **Flatpak‑first.** Sandboxed, no host packages, no `sudo`.
- 💾 **Your own presets.** Save the current settings under a name, and switch
  presets from the menu or from the tray.
- ⌨️ **Command line.** Toggle processing or monitoring, or load a preset, from a
  terminal or a key binding.
- 👓 **Themes and zoom.** Pick a theme, enlarge the interface, and point at any
  setting to read what it does.

> **Works great with:** Discord, OBS, Zoom/Meet/Teams, browser calls, recording into
> Audacity or Reaper — anything that lets you choose an input device.

---

## 🎥 The signal chain

```mermaid
flowchart LR
    MIC["🎤 Your mic<br/>(any PipeWire source)"] --> HPF["High-pass"]
    HPF --> NS["Noise suppression"]
    NS --> GATE["Noise gate"]
    GATE --> COMP["Compressor"]
    COMP --> DEESS["De-esser"]
    DEESS --> EQ["3-band EQ"]
    EQ --> LIM["Limiter"]
    LIM --> SRC["🎚️ Vocalis<br/>(processed mic)"]
    LIM --> MON["🎧 Monitor<br/>your headphones"]
    SRC --> APPS["💬 Discord · OBS · Zoom · browser"]
    style SRC fill:#1d99f3,stroke:#0b76c4,color:#fff
    style MON fill:#2ea043,stroke:#1a7f37,color:#fff
    style MIC fill:#2a2e32,stroke:#444,color:#eee
    style APPS fill:#2a2e32,stroke:#444,color:#eee
```

---

## 🤔 Why?

Logitech's **Blue VO!CE** does this on Windows and has no Linux counterpart. The
usual answer here is EasyEffects plus a pile of LSP/Calf plug‑ins — a second
application to keep running, a plug‑in ecosystem to install, and a graph to
understand before you can make your voice sound better.

The reason people reach for those plug‑ins is that PipeWire's own filter‑chain
cannot do this alone: as of 1.6 its built‑ins cover biquads, a parametric EQ, a
convolver, a delay and a `noisegate` — but **no compressor, no de‑esser and no
limiter**, which are exactly the stages that make a voice sound broadcast‑ready.

So Vocalis brings its own. The DSP is a few hundred lines of Rust inside the app,
which is what lets the whole thing be *one* sandboxed program on top of stock
PipeWire, with a slider for every parameter and no graph to wire up.

---

## 📦 Installation

### Windows and macOS

Download `vocalis-setup.exe` or `Vocalis.dmg` from the
[latest release](https://github.com/geodro/vocalis/releases/latest).

Only a driver can add a microphone to these systems, so Vocalis plays into a virtual
cable instead. Install one once: [VB‑CABLE](https://vb-audio.com/Cable/) on Windows
or [BlackHole](https://existential.audio/blackhole/) on macOS. Vocalis finds it by
itself and shows you which microphone to pick in your other apps.

Both, and the AppImage, update themselves: when a new release is out, a row at the
top of the window offers to install it and restart. The Flatpak bundle does not:
install the new bundle to update it. The download is checked against
the SHA‑256 that GitHub publishes for it.

Neither download is signed with a paid certificate yet. Windows SmartScreen asks
once (*More info → Run anyway*); on macOS allow it under *System Settings → Privacy &
Security → Open Anyway*.

### Linux, option A — the pre‑built bundle (recommended)

Every push builds an installable `.flatpak` bundle in CI. Grab it from the
[latest release](https://github.com/geodro/vocalis/releases/latest), or straight from
a workflow run with the GitHub CLI:

```bash
gh run download --repo geodro/vocalis --name vocalis-flatpak
flatpak install --user --bundle vocalis.flatpak
flatpak run co.dumitres.Vocalis
```

No `sudo`, and it brings its own runtime.

### Linux, AppImage

Download `Vocalis-x86_64.AppImage` from the
[latest release](https://github.com/geodro/vocalis/releases/latest), make it
executable and run it. It needs PipeWire and a distribution from 2024 or newer
(glibc 2.39: Ubuntu 24.04, Fedora 40, Debian 13).

### Linux, option B — build the Flatpak yourself

```bash
git clone https://github.com/geodro/vocalis.git
cd vocalis
flatpak install --user -y flathub org.gnome.Sdk//50 org.gnome.Platform//50 \
  org.freedesktop.Sdk.Extension.llvm20//25.08
flatpak run org.flatpak.Builder --force-clean --user --install build-dir co.dumitres.Vocalis.json
flatpak run co.dumitres.Vocalis
```

### Linux, option C — run it from the source tree

```bash
cargo build --release
./target/release/vocalis
```

Needs the `libpipewire-0.3`, `libxkbcommon`, `wayland` and `libxcb` development packages, plus
`libclang` for the PipeWire bindings.

### Uninstall

```bash
flatpak uninstall --user co.dumitres.Vocalis
rm -f ~/.config/autostart/co.dumitres.Vocalis.desktop
rm -rf ~/.var/app/co.dumitres.Vocalis    # or ~/.config/vocalis when run from source
```

---

## ⚙️ Using it

1. Pick your real microphone under **Input**.
2. Turn on **Hear myself**, wearing headphones.
3. Pick a preset in the header, then adjust until it sounds right.
4. In your other app, choose **Vocalis (processed mic)** as the microphone.

| Section | What it is for |
|---|---|
| **Input** | Which microphone to use, its gain, and starting at login. `System default` follows your desktop. |
| **Monitor** | Hearing yourself. It never changes what other apps receive. |
| **High‑pass filter** | Rumble, desk thumps, air conditioning. 80–120 Hz suits most voices. |
| **Noise suppression** | Fans, hum, a noisy room. Lower *Amount* if your voice sounds watery. Adds 10–20 ms of delay. |
| **Noise gate** | Set *Threshold* just above your room noise. Raise *Hold* if word endings get cut. |
| **Compressor** | Lower *Threshold* or raise *Ratio* for a denser voice, then bring the level back with *Make‑up gain*. 4–8 dB of reduction on loud parts is a good target. |
| **De‑esser** | Set *Frequency* around 5–8 kHz, then lower *Threshold* until only "s" sounds move the meter. |
| **Equaliser** | Low for warmth, middle for presence or to remove a boxy sound, high for air. |
| **Limiter** | Leave it on. A `-1 dB` ceiling is a safe default. |
| **Output** | Final volume, and the meter of what apps receive. |

Some things that help:

- Point at a setting's name to read what it does.
- Double‑click a slider to reset it.
- The **Processing** switch turns the whole chain off, to compare with your raw
  microphone. A stage that is off looks faded.
- The header also has the themes and the zoom buttons. Ctrl with `+`, `-` or `0`
  zooms in, out or back.

Settings are saved as you change them and restored next launch.

### Your own presets

*Save current settings* in the preset menu writes one JSON file per preset, named
after it, to the `presets` folder, and *Manage your presets* deletes them:

| Install | Folder |
|---|---|
| Flatpak | `~/.var/app/co.dumitres.Vocalis/config/vocalis/presets/` |
| AppImage, from source | `~/.config/vocalis/presets/` |
| Windows | `%APPDATA%\vocalis\presets\` |
| macOS | `~/Library/Application Support/vocalis/presets/` |

Copy the files to back them up; files put there show up in the menu. Gains and
monitoring belong to your setup, so they are not part of a preset. Under Flatpak
a symlink pointing outside the app's folder needs access to its target, for
example `flatpak override --user --filesystem=~/dotfiles co.dumitres.Vocalis`.

---

## ⌨️ Command line

A running Vocalis can be controlled from a terminal or a key binding:

```bash
vocalis --toggle              # processing on or off
vocalis --toggle-monitor      # 'Hear myself' on or off
vocalis --preset "Noisy room" # a built-in preset or one of your own
```

With the Flatpak, write `flatpak run co.dumitres.Vocalis` in place of `vocalis`.
For example, in a Sway config:

```
bindsym $mod+m exec flatpak run co.dumitres.Vocalis --toggle
```

---

## 🧠 How it works

This describes Linux. Windows and macOS run the same chain over WASAPI and Core Audio
(`src/audio/cable.rs`), with a virtual cable standing in for the published source.

Vocalis is a PipeWire **client**, not a server module — which is what lets it live in
a sandbox. It runs its own main loop on a dedicated thread and owns three streams: a
capture stream on your real microphone, an `Audio/Source` node other apps record
from, and a playback stream for monitoring.

The capture callback does the DSP in place and pushes the result into two lock‑free
ring buffers, which the source and monitor callbacks drain. Each drain throws away a
backlog before reading, so a stretch where nobody was recording cannot turn into
permanent delay. Capture and source share a `node.link-group`: that is what stops the
session manager from ever linking Vocalis's own output back into its input when the
processed mic becomes your default one.

Parameters cross from the GUI to the audio thread as plain atomics — no locks, no
allocation, nothing that can block a realtime callback. The chain snapshots them once
per block and only recomputes filter coefficients when something actually changed.

The chain itself, in signal order: high‑pass biquad → RNNoise (through
[nnnoiseless](https://github.com/jneem/nnnoiseless), on 480‑sample frames at
48 kHz, resampled when the device runs at another rate) → gate (peak follower with
hysteresis and a hold counter) → feed‑forward compressor with a soft‑knee curve in
the log domain → de‑esser splitting at an adjustable frequency and recombining as
`low + gain × high` → low shelf, peaking mid and high shelf → output gain → peak
limiter with a fast attack and a hard ceiling.

The tray icon is a StatusNotifierItem. Inside Flatpak it deliberately runs *without*
owning a well‑known D‑Bus name, which is the documented workaround for sandboxed SNI
clients.

---

## 🩹 Troubleshooting

- **Vocalis isn't in my app's microphone list.** It only exists while Vocalis is
  running. Confirm with `pactl list sources short | grep vocalis`. Some apps cache
  their device list — reopen their audio settings, or restart them once.
- **I can't hear myself.** *Hear myself* has to be on. The sound goes to your
  **default output**, so make your headphones the default. Check with `wpctl status`.
- **It sounds gated off / too quiet.** The gate threshold is above your voice. Lower
  it until the gate's gain‑reduction readout sits at `0.0 dB` while you talk.
- **The tray menu does not open.** Some bars, such as `swaybar`, show tray icons but
  not their menus. Use `waybar`, or the command line.
- **The tray icon is missing.** Your desktop needs a StatusNotifier host. KDE Plasma
  has one built in; on GNOME install the AppIndicator extension. Vocalis still runs
  fine without one — it just cannot be reopened from the tray.
- **Autostart didn't stick.** The switch works on the full desktops, such as GNOME
  and KDE. Anywhere else, and where a desktop refuses, it stays off and Vocalis
  shows what to add to your startup file, for Sway:
  `exec flatpak run co.dumitres.Vocalis --hidden`.
- **Nothing at all is running.** `pw-cli info 0` has to work first — everything here
  assumes a live PipeWire session.

---

## 🛠️ Development

```bash
cargo test                                # DSP and preset behaviour
python3 build-aux/gen-cargo-sources.py    # after any dependency change
```

`build-aux/gen-cargo-sources.py` regenerates the vendored crate list for Flatpak
straight from `Cargo.lock`; it needs no network, because every checksum is already
in the lock file. CI fails if the generated file is stale.

Before submitting to Flathub, check it the way Flathub does:

```bash
flatpak run --command=flatpak-builder-lint org.flatpak.Builder manifest co.dumitres.Vocalis.json
flatpak run --command=flatpak-builder-lint org.flatpak.Builder appstream data/co.dumitres.Vocalis.metainfo.xml
flatpak run --command=flatpak-builder-lint org.flatpak.Builder builddir build-dir
```

---

## 🙏 Credits

Inspired by Logitech's **Blue VO!CE**, and built on the work of the
[PipeWire](https://pipewire.org/) project and the
[pipewire‑rs](https://gitlab.freedesktop.org/pipewire/pipewire-rs) /
[GPUI](https://gpui.rs/) / [GPUI Kit](https://gpui-kit.com/) libraries. Noise
suppression is Xiph's [RNNoise](https://jmvalin.ca/demo/rnnoise/), via the
[nnnoiseless](https://github.com/jneem/nnnoiseless) port.

## 📄 License

[GPL‑3.0‑or‑later](LICENSE) © George Dumitrescu
