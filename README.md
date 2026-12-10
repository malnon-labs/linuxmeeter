# linuxmeeter (fork)

A fork of [linuxmeeter](https://github.com/dslapelis/linuxmeeter) by Daniel
Slapelis. What's changed is listed first; the original README follows.

## Changes in this fork

**Added**
- A third hardware output (A3)
- **An Apps panel** (gear icon) to pick which channel each app always plays on,
  for example your browser on one and voice chat on another. Whatever is making
  sound shows up in the list. Only the apps you set are saved, so every game you
  launch once doesn't pile up there
- **A restart audio button** (top right) for when a microphone or output gets
  stuck. It reloads the hardware inputs and outputs without closing the app.
  Your devices and settings stay as they are, and the virtual devices stay up
- RNNoise noise suppression on microphone inputs
- **A resizable window.** The whole mixer shrinks to fit as you resize it.
  The color pad hides when the window is short, and the outputs move under the
  inputs when it gets narrow, so every channel stays in view. The window
  reopens at the size you left it. Built on work by Kian Ross
- **Tray clicks.** A left click opens the mixer and another closes it back to
  the tray; a right click shows the menu

**Improved**
- Much less memory in the tray: about 242 MB down to 120 MB on my system,
  because closing the window unloads the web UI and pauses the level meters
- Any audio device can be selected, including virtual ones

**Fixed**
- Apps no longer end up on the wrong channel after you quit and reopen the mixer
  (a browser playing on the game channel, for example). Set them in the Apps
  panel and they move back
- Outputs reconnect when their device comes back
- A crash when PipeWire removes a device
- Mono microphones only playing on one side
- Scrolling over a fader no longer changes the volume when the mixer is
  scrolling

**Differences when installing**
- `libayatana-appindicator` is no longer needed
- The tray icon needs KDE, or GNOME with a tray extension
- Noise suppression needs `librnnoise_ladspa.so` in `~/.ladspa` or a system
  LADSPA folder. Without it everything else still works. To turn it off for
  one input, set `denoise = false` on that strip in your profile

## Screenshots of this fork

![The mixer at its default size](docs/fork/default.png)

### Apps panel

![Choosing which channel each app plays on](docs/fork/apps.png)

### Resizing

Narrower, the whole mixer scales down:

![Narrower window](docs/fork/narrower.png)

Shorter, the color pad hides:

![Short window](docs/fork/short.png)

Small, the outputs move under the inputs. The Apps panel fits here too:

<p>
  <img src="docs/fork/small.png" width="48%" alt="Small window with outputs under the inputs">
  <img src="docs/fork/apps-small.png" width="48%" alt="Apps panel in a small window">
</p>

---

# Original README

The screenshots below are from the original app.

A VoiceMeeter-style virtual audio mixer for Linux, built natively on
**PipeWire**. Route any app or microphone through gated, compressed, EQ'd
channel strips into hardware outputs and virtual microphones that Discord,
OBS, or any recorder can use.

![linuxmeeter](docs/screenshot.png)

## Features

- **Input strips** — hardware strips capture real devices (mic, line in);
  virtual strips appear as output devices apps can play into
  (System / Music / Chat out of the box)
- **Per-strip DSP** — gate, compressor (with transfer-curve editor),
  4-band parametric EQ with an interactive response curve, and a
  VoiceMeeter-style **voice color** XY pad — all powered by the
  [LSP](https://lsp-plug.in) LV2 plugins inside PipeWire filter-chains

  ![EQ panel](docs/screenshot-eq.png)

  ![Dynamics panel](docs/screenshot-dyn.png)

- **Output buses** — A1/A2 to hardware devices, B1/B2 as **virtual
  microphones** (post-limiter) selectable in any app
- **Routing matrix** — A1/A2/B1/B2 toggles per strip, applied as live
  PipeWire links; mute/solo; peak/RMS metering with clip latch at 30 fps
- **Default-output takeover** — one click makes the System strip your
  default sink so *all* desktop audio flows through the mixer
- **Profiles** — everything persists to `~/.config/linuxmeeter/` (TOML,
  hand-editable) and restores on launch; tray icon + close-to-tray +
  optional autostart keep your devices alive from login
- **Clean by design** — all virtual devices live in-process and vanish
  completely when the app exits; WirePlumber is never left managing our
  volumes

## Requirements

- PipeWire ≥ 1.0 with WirePlumber (the pulse compatibility layer is used by
  most apps, but linuxmeeter itself talks native PipeWire)
- `lsp-plugins-lv2` (gate/compressor/EQ/limiter DSP)
- `webkit2gtk-4.1`, `gtk3`, `libayatana-appindicator` (UI shell + tray)

## Building

```sh
pnpm install
pnpm tauri dev          # development (mixer runs against your live graph)
pnpm tauri build --no-bundle   # release binary at target/release/linuxmeeter
```

Arch users: see `packaging/PKGBUILD`.

## Development notes

- `pnpm dev` in a plain browser runs the full UI against a **mock backend**
  with simulated meters — the design-iteration environment.
- The workspace splits into `lm-protocol` (shared types), `lm-engine`
  (all PipeWire code, testable headless — see `examples/`), and `src-tauri`
  (shell + IPC).
- `cargo run --example graph -p lm-engine` drives the full audio topology
  from a REPL without the UI.

## License

GPL-3.0-or-later. Bundled fonts (Inter, JetBrains Mono) are under the SIL
Open Font License.
