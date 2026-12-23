use nih_plug::prelude::*;
use std::sync::Arc;

pub mod dsp;
mod editor;
use dsp::{Channel, Controls};

const DRY_DELAY: usize = dsp::LATENCY as usize;
const BYPASS_FADE_SECONDS: f32 = 0.005;

struct SlamRat {
    params: Arc<SlamRatParams>,
    channels: [Channel; 2],
    tail_samples: u32,
    dry_delay: [[f32; DRY_DELAY]; 2],
    dry_position: usize,
    dry_mix: f32,
    bypass_step: f32,
}

#[derive(Params)]
struct SlamRatParams {
    #[id = "input"]
    input: FloatParam,
    #[id = "drive"]
    drive: FloatParam,
    #[id = "crossover"]
    crossover: FloatParam,
    #[id = "weight"]
    weight: FloatParam,
    #[id = "grind"]
    grind: FloatParam,
    #[id = "filter"]
    filter: FloatParam,
    #[id = "dirt"]
    dirt: FloatParam,
    #[id = "output"]
    output: FloatParam,
    #[id = "bypass"]
    bypass: BoolParam,
}

fn db_param(name: &str, value: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, value, FloatRange::Linear { min, max })
        .with_unit(" dB")
        .with_smoother(SmoothingStyle::Linear(20.0))
}

fn hz_param(name: &str, value: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(
        name,
        value,
        FloatRange::Skewed {
            min,
            max,
            factor: FloatRange::skew_factor(-2.0),
        },
    )
    .with_unit(" Hz")
    .with_smoother(SmoothingStyle::Logarithmic(40.0))
}

impl Default for SlamRatParams {
    fn default() -> Self {
        let c = Controls::default();
        Self {
            input: db_param("Input", c.input_db, -24.0, 24.0),
            drive: db_param("Drive", c.drive_db, 0.0, 54.0),
            crossover: hz_param("Crossover", c.crossover_hz, 60.0, 300.0),
            weight: db_param("Weight", c.weight_db, -24.0, 12.0),
            grind: FloatParam::new("Grind", c.grind, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(20.0)),
            filter: hz_param("Filter Cutoff", c.filter_hz, 700.0, 12000.0),
            dirt: db_param("Dirt Level", c.dirt_db, -60.0, 6.0),
            output: db_param("Output", c.output_db, -36.0, 6.0),
            bypass: BoolParam::new("Bypass", false).make_bypass(),
        }
    }
}

impl Default for SlamRat {
    fn default() -> Self {
        Self {
            params: Arc::new(SlamRatParams::default()),
            channels: std::array::from_fn(|_| Channel::new(48000.0)),
            tail_samples: dsp::tail_samples(48000.0),
            dry_delay: [[0.0; DRY_DELAY]; 2],
            dry_position: 0,
            dry_mix: 0.0,
            bypass_step: (48000.0 * BYPASS_FADE_SECONDS).recip(),
        }
    }
}

impl SlamRat {
    fn process_audio(&mut self, buffer: &mut Buffer, bypassed: bool) {
        let mix_step = if bypassed {
            self.bypass_step
        } else {
            -self.bypass_step
        };
        for channel_samples in buffer.iter_samples() {
            // Advance smoothers once per frame, not once per channel.
            let controls = Controls {
                input_db: self.params.input.smoothed.next(),
                drive_db: self.params.drive.smoothed.next(),
                crossover_hz: self.params.crossover.smoothed.next(),
                weight_db: self.params.weight.smoothed.next(),
                grind: self.params.grind.smoothed.next(),
                filter_hz: self.params.filter.smoothed.next(),
                dirt_db: self.params.dirt.smoothed.next(),
                output_db: self.params.output.smoothed.next(),
            };
            self.dry_mix = (self.dry_mix + mix_step).clamp(0.0, 1.0);
            for (index, sample) in channel_samples.into_iter().enumerate() {
                let input = if sample.is_finite() { *sample } else { 0.0 };
                let dry = std::mem::replace(&mut self.dry_delay[index][self.dry_position], input);
                // Keep the filters running so switching the effect back on has no cold start.
                self.channels[index].set_controls(controls);
                let wet = self.channels[index].process(input);
                *sample = if self.dry_mix == 1.0 {
                    dry
                } else if self.dry_mix == 0.0 {
                    wet
                } else {
                    wet * (1.0 - self.dry_mix) + dry * self.dry_mix
                };
            }
            self.dry_position = (self.dry_position + 1) % DRY_DELAY;
        }
    }
}

impl Plugin for SlamRat {
    const NAME: &'static str = "Slam Rat";
    const VENDOR: &'static str = "Slam Rat";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(1),
            ..AudioIOLayout::const_default()
        },
    ];
    const SAMPLE_ACCURATE_AUTOMATION: bool = true;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(self.params.clone())
    }

    fn initialize(
        &mut self,
        _layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl InitContext<Self>,
    ) -> bool {
        self.channels = std::array::from_fn(|_| Channel::new(buffer_config.sample_rate));
        self.tail_samples = dsp::tail_samples(buffer_config.sample_rate);
        self.bypass_step = (buffer_config.sample_rate * BYPASS_FADE_SECONDS).recip();
        self.reset();
        context.set_latency_samples(dsp::LATENCY);
        true
    }

    fn reset(&mut self) {
        for channel in &mut self.channels {
            channel.reset();
        }
        self.dry_delay.fill([0.0; DRY_DELAY]);
        self.dry_position = 0;
        self.dry_mix = if self.params.bypass.value() { 1.0 } else { 0.0 };
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        self.process_audio(buffer, self.params.bypass.value());
        // Returning Normal advertises kNoTail in VST3 and can truncate FIR
        // output and recursive-filter decay when the host suspends silent input.
        ProcessStatus::Tail(self.tail_samples)
    }
}

impl Vst3Plugin for SlamRat {
    const VST3_CLASS_ID: [u8; 16] = *b"SlamRatBassFx001";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Fx, Vst3SubCategory::Distortion];
}

nih_export_vst3!(SlamRat);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bypass_passes_dry_stereo_at_the_reported_latency() {
        let mut plugin = SlamRat::default();
        assert!(plugin.params.bypass.flags().contains(ParamFlags::BYPASS));
        assert!(!plugin.params.bypass.value());

        let mut left = [0.0; 512];
        let mut right = [0.0; 512];
        // Let the bypass fade settle before the impulses.
        left[300] = 0.75;
        right[301] = -0.5;
        let mut buffer = Buffer::default();
        // Both channels have the same length and remain live through processing.
        unsafe {
            buffer.set_slices(left.len(), |channels| {
                channels.extend([&mut left[..], &mut right[..]])
            });
        }
        plugin.process_audio(&mut buffer, true);

        let mut expected_left = [0.0; 512];
        let mut expected_right = [0.0; 512];
        expected_left[300 + DRY_DELAY] = 0.75;
        expected_right[301 + DRY_DELAY] = -0.5;
        assert_eq!(left, expected_left);
        assert_eq!(right, expected_right);
    }
}
