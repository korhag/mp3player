use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, Write};
use std::num::{NonZeroU16, NonZeroU32};
use std::path::Path;
use std::time::Duration;

use rodio::decoder::DecoderBuilder;
use rodio::source::UniformSourceIterator;
use rodio::{Decoder, Source};
use shine_rs::{Mp3Encoder, Mp3EncoderConfig, StereoMode};
use tempfile::{NamedTempFile, TempPath};

use crate::podcast::{ClipRange, Episode};

use super::stream;

const RATE: u32 = 44_100;
const CHANNELS: u16 = 2;

pub fn prepare_clip(episode: &Episode, range: ClipRange) -> Result<TempPath, String> {
    let mut file = tempfile::Builder::new()
        .suffix(".wav")
        .tempfile()
        .map_err(message)?;
    let format = hound::WavSpec {
        channels: CHANNELS,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer =
        hound::WavWriter::new(BufWriter::new(file.as_file_mut()), format).map_err(message)?;
    read_segment(episode, range, |samples| {
        for &sample in samples {
            writer.write_sample(sample).map_err(message)?;
        }
        Ok(())
    })?;
    writer.finalize().map_err(message)?;
    Ok(file.into_temp_path())
}

pub fn export_mp3(episode: &Episode, range: ClipRange, path: &Path) -> Result<(), String> {
    if let Some(source) = &episode.local_path
        && (source == path
            || source
                .canonicalize()
                .ok()
                .zip(path.canonicalize().ok())
                .is_some_and(|(source, output)| source == output))
    {
        return Err("Choose a new filename for the clip to keep the source episode.".to_string());
    }
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = NamedTempFile::new_in(directory).map_err(message)?;
    let config = Mp3EncoderConfig::new()
        .sample_rate(RATE)
        .bitrate(128)
        .channels(CHANNELS as u8)
        .stereo_mode(StereoMode::Stereo);
    let mut encoder = Mp3Encoder::new(config).map_err(message)?;
    let mut output = BufWriter::new(file.as_file_mut());
    read_segment(episode, range, |samples| {
        for frame in encoder.encode_interleaved(samples).map_err(message)? {
            output.write_all(&frame).map_err(message)?;
        }
        Ok(())
    })?;
    output
        .write_all(&encoder.finish().map_err(message)?)
        .map_err(message)?;
    output.flush().map_err(message)?;
    drop(output);
    file.as_file().sync_all().map_err(message)?;
    file.persist(path).map_err(message)?;
    Ok(())
}

fn read_segment(
    episode: &Episode,
    range: ClipRange,
    output: impl FnMut(&[i16]) -> Result<(), String>,
) -> Result<(), String> {
    if !range.is_valid() {
        return Err("The clip must end after it starts.".to_string());
    }
    if let Some(path) = episode.local_path.as_ref().filter(|path| path.is_file()) {
        extract(
            range,
            || {
                let file = File::open(path).map_err(message)?;
                let length = file.metadata().ok().map(|metadata| metadata.len());
                Ok(((), decoder(BufReader::new(file), length)?))
            },
            output,
        )
    } else {
        extract(
            range,
            || {
                let (reader, runtime) = stream::open_blocking(&episode.audio_url)?.into_parts();
                let length = reader.content_length();
                Ok((runtime, decoder(reader, length)?))
            },
            output,
        )
    }
}

fn decoder<R: Read + Seek + Send + Sync + 'static>(
    reader: R,
    length: Option<u64>,
) -> Result<Decoder<R>, String> {
    let mut builder = DecoderBuilder::new().with_data(reader);
    if let Some(length) = length.filter(|&length| length > 0) {
        builder = builder.with_byte_len(length);
    }
    builder.build().map_err(message)
}

fn extract<R: Read + Seek + Send + Sync + 'static, G>(
    range: ClipRange,
    open: impl Fn() -> Result<(G, Decoder<R>), String>,
    mut output: impl FnMut(&[i16]) -> Result<(), String>,
) -> Result<(), String> {
    let (mut guard, mut audio) = open()?;
    let start = Duration::from_millis(range.start_ms);
    let mut skip = 0;
    if !start.is_zero() && audio.try_seek(start).is_err() {
        // Seeking can advance the decoder before returning an error. Open
        // a clean reader before counting samples from the start of the episode.
        drop(audio);
        drop(guard);
        (guard, audio) = open()?;
        skip = sample_offset(range.start_ms)?;
    }
    let length = sample_offset(range.end_ms)? - sample_offset(range.start_ms)?;
    let mut source = UniformSourceIterator::new(
        audio,
        NonZeroU16::new(CHANNELS).unwrap(),
        NonZeroU32::new(RATE).unwrap(),
    );
    if skip > 0 && source.nth(skip - 1).is_none() {
        return Err("The episode ends before this clip starts.".to_string());
    }
    let mut remaining = length;
    let mut buffer = Vec::with_capacity(8192);
    while remaining > 0 {
        let count = remaining.min(buffer.capacity());
        buffer.extend(source.by_ref().take(count).map(|sample| {
            (sample * 32768.0)
                .round()
                .clamp(i16::MIN as f32, i16::MAX as f32) as i16
        }));
        if buffer.len() != count {
            return Err("The episode ends before the clip's end time.".to_string());
        }
        output(&buffer)?;
        remaining -= count;
        buffer.clear();
    }
    drop(source);
    drop(guard);
    Ok(())
}

fn sample_offset(milliseconds: u64) -> Result<usize, String> {
    let frames = u128::from(milliseconds) * u128::from(RATE) / 1000;
    usize::try_from(frames * u128::from(CHANNELS))
        .map_err(|_| "The clip time is too large.".to_string())
}

fn message(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_episode(path: &Path) -> Episode {
        let mut wave = hound::WavWriter::create(
            path,
            hound::WavSpec {
                channels: 1,
                sample_rate: RATE,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for frame in 0..3 * RATE {
            let value = if (RATE..2 * RATE).contains(&frame) {
                let angle = frame as f32 * 440.0 * std::f32::consts::TAU / RATE as f32;
                (angle.sin() * 15_000.0) as i16
            } else {
                0
            };
            wave.write_sample(value).unwrap();
        }
        wave.finalize().unwrap();
        Episode {
            guid: "test".to_string(),
            title: "Test episode".to_string(),
            audio_url: "http://127.0.0.1:9/episode.wav".to_string(),
            local_path: Some(path.to_path_buf()),
            duration_secs: 3,
            published_secs: None,
        }
    }

    #[test]
    fn prepared_audio_stops_at_the_boundary_and_mp3_contains_the_selected_audio() {
        let dir = tempfile::tempdir().unwrap();
        let episode = write_episode(&dir.path().join("episode.wav"));
        let range = ClipRange {
            start_ms: 1200,
            end_ms: 1850,
        };
        let wave = prepare_clip(&episode, range).unwrap();
        let mut wave = hound::WavReader::open(&wave).unwrap();
        assert_eq!(wave.duration(), RATE * 650 / 1000);
        assert!(
            wave.samples::<i16>()
                .take(4000)
                .any(|sample| sample.unwrap().abs() > 10_000)
        );

        let path = dir.path().join("excerpt.mp3");
        export_mp3(&episode, range, &path).unwrap();
        let file = File::open(path).unwrap();
        let length = file.metadata().unwrap().len();
        let samples = decoder(BufReader::new(file), Some(length))
            .unwrap()
            .collect::<Vec<_>>();
        let duration = samples.len() as f64 / (f64::from(RATE) * f64::from(CHANNELS));
        assert!(
            (duration - 0.650).abs() < 0.065,
            "MP3 duration was {duration}"
        );
        let middle = &samples[12_000..24_000];
        assert!(middle.iter().any(|sample| sample.abs() > 0.15));
    }

    #[test]
    fn failed_audio_export_keeps_the_destination() {
        let dir = tempfile::tempdir().unwrap();
        let episode = write_episode(&dir.path().join("episode.wav"));
        let path = dir.path().join("existing.mp3");
        std::fs::write(&path, b"existing audio").unwrap();
        let invalid_range = ClipRange {
            start_ms: 2500,
            end_ms: 3200,
        };
        assert!(export_mp3(&episode, invalid_range, &path).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"existing audio");
    }

    #[test]
    fn a_streamed_episode_can_supply_a_clip_without_a_download() {
        crate::config::with_test_data(|directory| {
            let episode_path = directory.join("episode.wav");
            let mut episode = write_episode(&episode_path);
            let body = std::fs::read(&episode_path).unwrap();
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            episode.audio_url = format!("http://{}/episode.wav", listener.local_addr().unwrap());
            episode.local_path = None;
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0; 2048];
                let _ = stream.read(&mut request).unwrap();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: audio/wav\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                stream.write_all(&body).unwrap();
            });
            let range = ClipRange {
                start_ms: 1200,
                end_ms: 1500,
            };
            let path = prepare_clip(&episode, range).unwrap();
            let mut wave = hound::WavReader::open(&path).unwrap();
            assert_eq!(wave.duration(), RATE * 300 / 1000);
            assert!(
                wave.samples::<i16>()
                    .take(4000)
                    .any(|sample| sample.unwrap().abs() > 10_000)
            );
            server.join().unwrap();
        });
    }
}
