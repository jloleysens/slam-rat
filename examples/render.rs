//! Offline audition: cargo run --release --example render -- input.wav output.wav
//! With only an output path, generates a synthetic bass DI and processes it.
use slam_rat::dsp::{Channel, Controls};
use std::{error::Error, f32::consts::TAU, path::Path};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.is_empty() || args.len() > 2 {
        return Err("Usage: render [input.wav] output.wav".into());
    }
    let (spec, input) = if args.len() == 2 {
        let mut reader = hound::WavReader::open(&args[0])?;
        let spec = reader.spec();
        if spec.channels == 0 || spec.channels > 2 {
            return Err("Input must be mono or stereo".into());
        }
        let input: Vec<f32> = match spec.sample_format {
            hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
            hound::SampleFormat::Int => {
                let scale = 2.0_f32.powi(spec.bits_per_sample as i32 - 1);
                reader
                    .samples::<i32>()
                    .map(|x| x.map(|s| s as f32 / scale))
                    .collect::<Result<_, _>>()?
            }
        };
        (spec, input)
    } else {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let input = (0..spec.sample_rate * 8)
            .map(|i| {
                let t = i as f32 / spec.sample_rate as f32;
                let note = (t / 0.5).floor() as usize % 4;
                let hz = [41.203, 41.203, 48.999, 36.708][note];
                let age = t % 0.5;
                let envelope = (age / 0.003).min(1.0) * (-age * 4.0).exp();
                let mut wave = 0.0;
                for harmonic in 1..=12 {
                    wave += (TAU * hz * harmonic as f32 * age).sin() / (harmonic as f32).powf(1.5);
                }
                wave * envelope * 0.22
            })
            .collect();
        (spec, input)
    };
    let output_path = Path::new(args.last().unwrap());
    if args.len() == 2
        && Path::new(&args[0]).canonicalize()? == output_path.canonicalize().unwrap_or_default()
    {
        return Err("Input and output must be different files".into());
    }
    if output_path.exists() {
        return Err("Output already exists; choose a new filename".into());
    }
    if let Some(parent) = output_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut channels: Vec<_> = (0..spec.channels)
        .map(|_| Channel::new(spec.sample_rate as f32))
        .collect();
    for channel in &mut channels {
        channel.set_controls(Controls::default());
    }
    let mut writer = hound::WavWriter::create(
        output_path,
        hound::WavSpec {
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
            ..spec
        },
    )?;
    // Include the delayed tail; offline renders retain the plugin's latency.
    let tail_samples =
        spec.channels as usize * slam_rat::dsp::tail_samples(spec.sample_rate as f32) as usize;
    for (i, sample) in input
        .into_iter()
        .chain(std::iter::repeat_n(0.0, tail_samples))
        .enumerate()
    {
        writer.write_sample(channels[i % spec.channels as usize].process(sample))?;
    }
    writer.finalize()?;
    println!("Wrote {}", output_path.display());
    Ok(())
}
