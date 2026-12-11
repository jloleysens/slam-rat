//! Allocation-free, fixed-4x DSP. Both branches share interpolation/decimation
//! so the clean lows do not arrive ahead of the distorted highs.
use std::f64::consts::PI;

pub const OVERSAMPLE: usize = 4;
const TAPS: usize = 97;
pub const LATENCY: u32 = ((TAPS - 1) / OVERSAMPLE) as u32;

/// Half a second lets the slowest pole (10 Hz DC removal) decay below
/// audibility, plus the full FIR impulse-response length rather than just delay.
pub fn tail_samples(sample_rate: f32) -> u32 {
    (sample_rate * 0.5).ceil() as u32 + 2 * LATENCY
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Controls {
    pub input_db: f32,
    pub drive_db: f32,
    pub crossover_hz: f32,
    pub weight_db: f32,
    pub grind: f32,
    pub filter_hz: f32,
    pub dirt_db: f32,
    pub output_db: f32,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            input_db: 0.0,
            drive_db: 30.0,
            crossover_hz: 140.0,
            weight_db: 0.0,
            grind: 0.6,
            filter_hz: 3500.0,
            dirt_db: -12.0,
            output_db: -6.0,
        }
    }
}

fn gain(db: f32) -> f64 {
    10.0_f64.powf(db as f64 / 20.0)
}

#[derive(Clone)]
struct Fir {
    coefficients: [f64; TAPS],
    history: [f64; TAPS],
    position: usize,
}

impl Default for Fir {
    fn default() -> Self {
        // Blackman-windowed sinc. Passband stops short of base-rate Nyquist.
        let cutoff = 0.45 / OVERSAMPLE as f64;
        let mut coefficients = [0.0; TAPS];
        for (i, coefficient) in coefficients.iter_mut().enumerate() {
            let x = i as f64 - (TAPS - 1) as f64 / 2.0;
            let sinc = if x == 0.0 {
                2.0 * cutoff
            } else {
                (2.0 * PI * cutoff * x).sin() / (PI * x)
            };
            let phase = 2.0 * PI * i as f64 / (TAPS - 1) as f64;
            *coefficient = sinc * (0.42 - 0.5 * phase.cos() + 0.08 * (2.0 * phase).cos());
        }
        let sum: f64 = coefficients.iter().sum();
        for coefficient in &mut coefficients {
            *coefficient /= sum;
        }
        Self {
            coefficients,
            history: [0.0; TAPS],
            position: 0,
        }
    }
}

impl Fir {
    fn tick(&mut self, input: f64) -> f64 {
        self.history[self.position] = input;
        let mut output = 0.0;
        let mut index = self.position;
        for coefficient in self.coefficients {
            output += coefficient * self.history[index];
            index = if index == 0 { TAPS - 1 } else { index - 1 };
        }
        self.position = (self.position + 1) % TAPS;
        output
    }

    fn reset(&mut self) {
        self.history.fill(0.0);
        self.position = 0;
    }
}

#[derive(Clone, Default)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    fn configure(&mut self, hz: f64, sample_rate: f64, highpass: bool) {
        let k = (PI * hz / sample_rate).tan();
        let norm = 1.0 / (1.0 + std::f64::consts::SQRT_2 * k + k * k);
        let b0 = if highpass { norm } else { k * k * norm };
        self.b = [b0, if highpass { -2.0 * b0 } else { 2.0 * b0 }, b0];
        self.a = [
            2.0 * (k * k - 1.0) * norm,
            (1.0 - std::f64::consts::SQRT_2 * k + k * k) * norm,
        ];
    }

    fn tick(&mut self, input: f64) -> f64 {
        let output = self.b[0] * input + self.z[0];
        self.z[0] = self.b[1] * input - self.a[0] * output + self.z[1];
        self.z[1] = self.b[2] * input - self.a[1] * output;
        output
    }
}

#[derive(Clone, Default)]
struct OnePole {
    coefficient: f64,
    state: f64,
}

impl OnePole {
    fn configure(&mut self, hz: f64, sample_rate: f64) {
        self.coefficient = 1.0 - (-2.0 * PI * hz / sample_rate).exp();
    }

    fn tick(&mut self, input: f64) -> f64 {
        self.state += self.coefficient * (input - self.state);
        self.state
    }
}

pub struct Channel {
    sample_rate: f64,
    controls: Controls,
    input_gain: f64,
    drive: f64,
    weight: f64,
    grind: f64,
    dirt: f64,
    output_gain: f64,
    up: Fir,
    down: Fir,
    low: [Biquad; 2],
    high: [Biquad; 2],
    mid_low: OnePole,
    mid_high: OnePole,
    tone: OnePole,
    dc: OnePole,
}

impl Channel {
    pub fn new(sample_rate: f32) -> Self {
        let mut channel = Self {
            sample_rate: sample_rate as f64 * OVERSAMPLE as f64,
            controls: Controls::default(),
            input_gain: 1.0,
            drive: 1.0,
            weight: 1.0,
            grind: 0.0,
            dirt: 1.0,
            output_gain: 1.0,
            up: Fir::default(),
            down: Fir::default(),
            low: Default::default(),
            high: Default::default(),
            mid_low: OnePole::default(),
            mid_high: OnePole::default(),
            tone: OnePole::default(),
            dc: OnePole::default(),
        };
        channel.mid_low.configure(650.0, channel.sample_rate);
        channel.mid_high.configure(1800.0, channel.sample_rate);
        channel.dc.configure(10.0, channel.sample_rate);
        channel.configure(Controls::default(), true);
        channel
    }

    pub fn set_controls(&mut self, controls: Controls) {
        self.configure(controls, false);
    }

    fn configure(&mut self, c: Controls, force: bool) {
        if force || c.crossover_hz != self.controls.crossover_hz {
            for filter in &mut self.low {
                filter.configure(c.crossover_hz as f64, self.sample_rate, false);
            }
            for filter in &mut self.high {
                filter.configure(c.crossover_hz as f64, self.sample_rate, true);
            }
        }
        if force || c.filter_hz != self.controls.filter_hz {
            self.tone.configure(c.filter_hz as f64, self.sample_rate);
        }
        if force || c.input_db != self.controls.input_db {
            self.input_gain = gain(c.input_db);
        }
        if force || c.drive_db != self.controls.drive_db {
            self.drive = gain(c.drive_db);
        }
        if force || c.weight_db != self.controls.weight_db {
            self.weight = gain(c.weight_db);
        }
        self.grind = c.grind as f64 * 3.0;
        if force || c.dirt_db != self.controls.dirt_db {
            self.dirt = gain(c.dirt_db);
        }
        if force || c.output_db != self.controls.output_db {
            self.output_gain = gain(c.output_db);
        }
        self.controls = c;
    }

    pub fn reset(&mut self) {
        self.up.reset();
        self.down.reset();
        for filter in self.low.iter_mut().chain(self.high.iter_mut()) {
            filter.z = [0.0; 2];
        }
        self.mid_low.state = 0.0;
        self.mid_high.state = 0.0;
        self.tone.state = 0.0;
        self.dc.state = 0.0;
    }

    pub fn process(&mut self, input: f32) -> f32 {
        // Prevent a broken upstream plugin from poisoning recursive state.
        let input = if input.is_finite() { input as f64 } else { 0.0 };
        let mut output = 0.0;
        for phase in 0..OVERSAMPLE {
            let interpolated = self.up.tick(if phase == 0 {
                input * self.input_gain * OVERSAMPLE as f64
            } else {
                0.0
            });
            let low = self.low[0].tick(interpolated);
            let low = self.low[1].tick(low);
            let high = self.high[0].tick(interpolated);
            let high = self.high[1].tick(high);
            let mid = self.mid_high.tick(high) - self.mid_low.tick(high);
            let shaped = high + mid * self.grind;
            // Simplified op-amp rail saturation followed by symmetric hard
            // clipping. RAT-inspired, not a component-exact circuit model.
            let op_amp = (shaped * self.drive * 0.25).tanh() * 4.0;
            let clipped = op_amp.clamp(-1.0, 1.0);
            let filtered = self.tone.tick(clipped);
            let dirt = filtered - self.dc.tick(filtered);
            let combined = (low * self.weight + dirt * self.dirt) * self.output_gain;
            let decimated = self.down.tick(combined);
            // Phase zero gives an integer 24-base-sample FIR group delay.
            if phase == 0 {
                output = decimated;
            }
        }
        output as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(samples: &[f64]) -> f64 {
        (samples.iter().map(|x| x * x).sum::<f64>() / samples.len() as f64).sqrt()
    }

    #[test]
    fn lr4_recombination_has_unity_magnitude() {
        for hz in [30.0, 80.0, 140.0, 500.0, 3000.0, 10000.0] {
            let mut low = [Biquad::default(), Biquad::default()];
            let mut high = low.clone();
            for f in &mut low {
                f.configure(140.0, 48000.0, false);
            }
            for f in &mut high {
                f.configure(140.0, 48000.0, true);
            }
            let mut outputs = Vec::new();
            let mut inputs = Vec::new();
            for i in 0..48000 {
                let x = (2.0 * PI * hz * i as f64 / 48000.0).sin();
                let l = low[0].tick(x);
                let h = high[0].tick(x);
                let y = low[1].tick(l) + high[1].tick(h);
                if i > 24000 {
                    inputs.push(x);
                    outputs.push(y);
                }
            }
            assert!((rms(&outputs) / rms(&inputs) - 1.0).abs() < 0.002, "{hz}");
        }
    }

    #[test]
    fn resampler_latency_and_dc_gain() {
        let mut up = Fir::default();
        let mut down = Fir::default();
        let mut impulse = Vec::new();
        for i in 0..128 {
            for phase in 0..OVERSAMPLE {
                let x = if i == 0 && phase == 0 { 4.0 } else { 0.0 };
                let y = down.tick(up.tick(x));
                if phase == 0 {
                    impulse.push(y);
                }
            }
        }
        let peak = impulse
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        assert_eq!(peak, LATENCY as usize);
        assert!((impulse.iter().sum::<f64>() - 1.0).abs() < 0.001);
    }

    #[test]
    fn decimator_rejects_out_of_band_energy() {
        let mut filter = Fir::default();
        let mut outputs = Vec::new();
        for i in 0..16000 {
            let y = filter.tick((2.0 * PI * 0.22 * i as f64).sin());
            if i > 1000 {
                outputs.push(y);
            }
        }
        assert!(rms(&outputs) < 0.001);
    }

    #[test]
    fn low_fundamental_survives_extreme_drive() {
        let mut channel = Channel::new(48000.0);
        channel.set_controls(Controls {
            drive_db: 54.0,
            dirt_db: -60.0,
            output_db: 0.0,
            ..Controls::default()
        });
        let mut outputs = Vec::new();
        let mut inputs = Vec::new();
        for i in 0..48000 {
            let x = 0.25 * (2.0 * PI * 40.0 * i as f64 / 48000.0).sin();
            let y = channel.process(x as f32);
            if i > 24000 {
                inputs.push(x);
                outputs.push(y as f64);
            }
        }
        assert!((rms(&outputs) / rms(&inputs) - 1.0).abs() < 0.02);
    }

    #[test]
    fn silence_tail_reset_and_invalid_input_are_safe() {
        let mut channel = Channel::new(44100.0);
        for _ in 0..1000 {
            assert_eq!(channel.process(0.0), 0.0);
        }
        assert!(channel.process(f32::NAN).is_finite());
        for _ in 0..1000 {
            channel.process(0.5);
        }
        assert!(channel.process(0.0).abs() > 0.001);
        let mut last = 0.0;
        for _ in 0..tail_samples(44100.0) {
            last = channel.process(0.0);
        }
        assert!(last.abs() < 1e-8, "Reported tail must cover filter decay");
        channel.process(0.5);
        channel.reset();
        for _ in 0..1000 {
            assert_eq!(channel.process(0.0), 0.0);
        }
    }

    #[test]
    fn driven_midrange_produces_strong_odd_harmonics() {
        let mut channel = Channel::new(48000.0);
        let mut fundamental = [0.0; 2];
        let mut third = [0.0; 2];
        let count = 24000;
        for i in 0..count * 2 {
            let phase = 2.0 * PI * 1000.0 * i as f64 / 48000.0;
            let y = channel.process((0.2 * phase.sin()) as f32) as f64;
            if i >= count {
                fundamental[0] += y * phase.cos();
                fundamental[1] += y * phase.sin();
                third[0] += y * (3.0 * phase).cos();
                third[1] += y * (3.0 * phase).sin();
            }
        }
        let f = fundamental[0].hypot(fundamental[1]);
        let h = third[0].hypot(third[1]);
        assert!(h / f > 0.1, "The dirty branch should audibly hard clip");
    }

    #[test]
    fn parameter_extremes_remain_finite_at_common_sample_rates() {
        for sr in [22050.0, 44100.0, 48000.0, 96000.0, 192000.0] {
            let mut channel = Channel::new(sr);
            channel.set_controls(Controls {
                input_db: 24.0,
                drive_db: 54.0,
                crossover_hz: 300.0,
                filter_hz: 12000.0,
                grind: 1.0,
                weight_db: 12.0,
                dirt_db: 6.0,
                output_db: 6.0,
            });
            for i in 0..4000 {
                let y = channel.process((i as f32 * 0.3).sin());
                assert!(y.is_finite() && y.abs() < 1000.0);
            }
        }
    }
}
