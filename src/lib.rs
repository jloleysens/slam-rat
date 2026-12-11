use nih_plug::prelude::*;
use std::sync::Arc;

pub mod dsp;
use dsp::{Channel, Controls};

struct SlamRat {
    params: Arc<SlamRatParams>,
    channels: [Channel; 2],
    tail_samples: u32,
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
        }
    }
}

impl Default for SlamRat {
    fn default() -> Self {
        Self {
            params: Arc::new(SlamRatParams::default()),
            channels: std::array::from_fn(|_| Channel::new(48000.0)),
            tail_samples: dsp::tail_samples(48000.0),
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

    fn initialize(
        &mut self,
        _layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl InitContext<Self>,
    ) -> bool {
        self.channels = std::array::from_fn(|_| Channel::new(buffer_config.sample_rate));
        self.tail_samples = dsp::tail_samples(buffer_config.sample_rate);
        context.set_latency_samples(dsp::LATENCY);
        true
    }

    fn reset(&mut self) {
        for channel in &mut self.channels {
            channel.reset();
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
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
            for (index, sample) in channel_samples.into_iter().enumerate() {
                self.channels[index].set_controls(controls);
                *sample = self.channels[index].process(*sample);
            }
        }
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
