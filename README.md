# Slam Rat

Rust VST3 prototype for bass: protected lows beneath ugly hard-clipped mids.
RAT-inspired voicing, **not** an exact circuit model or an artist signature tone.

## Signal path

```
Input → 4× FIR interpolation → 140 Hz Linkwitz–Riley 24 dB/oct split
                               ├─ clean lows → Weight ─────────────────┐
                               └─ highs → mid emphasis → gain         │
                                  → op-amp approximation → hard clip  │
                                  → tone LP → DC removal → Dirt Level ┤
                                           Output → FIR decimation ──┘
```

The sum goes through one shared decimator. Both paths have the same resampling
delay (24 host samples, reported to the DAW). The LR4 split sums to a flat
magnitude response before nonlinear processing, though it is not linear-phase.
Tone filtering and distortion deliberately change the dirty branch's phase.
Fixed 4× oversampling reduces aliasing; it does not eliminate it.

## Build

With Rust 1.93+ and a native linker (macOS: Xcode Command Line Tools).
On Debian, install `build-essential pkg-config libx11-dev libx11-xcb-dev libgl-dev`
for the OpenGL editor.

```sh
cargo test --workspace --locked
cargo xtask bundle slam-rat --release --locked
```

The host helper adds Cargo to PATH and supports an optional user-local
Zig/Clang linker on Linux if a system `cc` is unavailable. Otherwise it uses
the native toolchain. Docker is not required.

```sh
bash scripts/cargo-host.sh test --workspace --locked
bash scripts/cargo-host.sh xtask bundle slam-rat --release --locked
```

Artifact: `target/bundled/Slam Rat.vst3/`. Builds target the current platform
only: the Linux `.so` cannot be used on macOS.

### macOS

Install Apple's command-line developer tools with `xcode-select --install`
if needed, and install Rust through [rustup](https://rustup.rs/). Then:

```sh
git clone https://github.com/jloleysens/slam-rat.git
cd slam-rat
cargo test --workspace --locked
cargo xtask bundle slam-rat --release --locked
```

The pinned Rust toolchain is installed automatically by rustup. A native build
matches the machine/toolchain architecture (Apple Silicon or Intel); use it
with a DAW running the same architecture.

For one universal bundle supporting both Apple Silicon and Intel:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo xtask bundle-universal slam-rat --release --locked
```

Install the **whole** `Slam Rat.vst3` directory into
`~/Library/Audio/Plug-Ins/VST3/` and rescan your VST3-capable DAW. If a copy
already exists, close the DAW and move that copy aside before installing.
The bundler attempts ad-hoc signing; this is a local development build, not a
Developer ID-signed/notarized distribution.

Logic Pro does not load VST3: it would need an AU version, which this project
does not currently provide.

### Linux

Copy the **whole** `Slam Rat.vst3` directory into `~/.vst3/` and rescan your DAW.

## Editor

![Slam Rat editor](assets/editor.png)

Drag a knob up or down to change its value. Hold Shift for fine adjustments
or double-click to reset the knob to its default. Use the host's bypass
button to bypass the effect and its parameter view for numeric values.

The hand-drawn editor artwork lives in `assets/artwork.svg`. After editing it,
render the entire SVG to `assets/artwork.png` at 1408 × 1200 in RGBA format.

Parameters and their stable IDs are saved/automated through NIH-plug. The plugin
reports a half-second filter tail plus the FIR response length to avoid a host
cutting off note endings.

## Starting settings

| Parameter | Default | What it does |
|---|---:|---|
| Input | 0 dB | DI calibration before both branches |
| Drive | 30 dB | Gain into the dirty clipping stages |
| Crossover | 140 Hz | Protect more/less of the fundamental |
| Weight | 0 dB | Clean-low level |
| Grind | 0.6 | Broad 650–1800 Hz pre-clipping emphasis |
| Filter Cutoff | 3500 Hz | Higher = brighter; lower = darker |
| Dirt Level | -12 dB | Clipped branch level |
| Output | -6 dB | Final trim |

For more violence, try Drive 42 dB, Grind 0.8, Filter 4500 Hz.
Adjust Dirt Level against Weight rather than driving the low branch.
Defaults assume a reasonably healthy DI; quiet recordings may need Input gain.
**No output limiter:** extreme settings can exceed 0 dBFS. Start playback quietly,
watch meters, and trim Output. The low path is intentionally uncompressed in v0.1.
There is no cab IR, gate, exact LM308 slew model, or component-level diode solver.

## Offline audition

```sh
# Synthetic bass phrase, not an artist tone reference:
bash scripts/cargo-host.sh run --release --example render -- renders/synthetic.wav
# Your mono/stereo PCM or float WAV DI:
bash scripts/cargo-host.sh run --release --example render -- references/my-di.wav renders/my-di-dirty.wav
```

The renderer refuses to overwrite an existing output and includes the FIR
latency/tail. Use a real DI to tune the effect; processing the commercial mix
will distort the drums/guitars too.

## Validation and next work

Unit tests cover crossover summing, resampling latency/gain, stopband rejection,
low-frequency retention, tail decay, reset, invalid samples, and sample-rate extremes.
The macOS editor has been checked in Pedalboard. A listening comparison is still required.
Next: level-matched DI audition, aliasing/CPU measurements, more precise RAT gain
shaping, optional low compression, and cabinet voicing.

## Licensing

Project source: GPL-3.0-or-later; see `LICENSE` and `COPYING`. NIH-plug is ISC, but its selected
VST3 bindings are GPLv3. Treat this build as GPL, and review all dependency and
SDK licenses before distribution, especially before considering closed source.
“RAT” refers to the reference pedal; this project is not affiliated with its
manufacturer or The Acacia Strain.
