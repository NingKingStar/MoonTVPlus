//! Room server-relayed mono PCM. Device streams are created only by the
//! room controls and are destroyed when those controls mute or leave.
use cpal::{
    Device, FromSample, Sample, SizedSample, Stream,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, mpsc},
};

pub const RATE: u32 = 16000;
const PACKET: usize = 1024;
pub fn devices(input: bool) -> Result<Vec<String>, String> {
    let host = cpal::default_host();
    let list = if input {
        host.input_devices()
    } else {
        host.output_devices()
    }
    .map_err(|e| e.to_string())?;
    Ok(list.filter_map(|d| d.name().ok()).collect())
}
fn device(input: bool, name: &str) -> Result<Device, String> {
    let host = cpal::default_host();
    if name.is_empty() {
        return (if input {
            host.default_input_device()
        } else {
            host.default_output_device()
        })
        .ok_or_else(|| "没有可用的默认音频设备".into());
    }
    let mut list = if input {
        host.input_devices()
    } else {
        host.output_devices()
    }
    .map_err(|e| e.to_string())?;
    list.find(|d| d.name().ok().as_deref() == Some(name))
        .ok_or_else(|| "所选设备已断开，请重新选择".into())
}
#[derive(Default)]
struct Encoder {
    phase: u64,
    sum: f32,
    count: u32,
    packet: Vec<u8>,
}
impl Encoder {
    fn push(&mut self, sample: f32, rate: u32, mut send: impl FnMut(Vec<u8>)) {
        self.sum += sample;
        self.count += 1;
        self.phase += u64::from(RATE);
        let value = (self.sum / self.count as f32).clamp(-1., 1.);
        if self.phase >= u64::from(rate) {
            self.sum = 0.;
            self.count = 0;
            while self.phase >= u64::from(rate) {
                self.phase -= u64::from(rate);
                self.packet
                    .extend_from_slice(&i16::from_sample(value).to_le_bytes());
                if self.packet.len() == 2 * PACKET {
                    send(std::mem::replace(
                        &mut self.packet,
                        Vec::with_capacity(2 * PACKET),
                    ));
                }
            }
        }
    }
}
pub fn microphone(
    name: &str,
    out: mpsc::SyncSender<Vec<u8>>,
    errors: mpsc::Sender<String>,
) -> Result<Stream, String> {
    input_stream(name, true, out, errors)
}
pub fn system_audio(
    out: mpsc::SyncSender<Vec<u8>>,
    errors: mpsc::Sender<String>,
) -> Result<Stream, String> {
    input_stream("", false, out, errors)
}
fn input_stream(
    name: &str,
    microphone: bool,
    out: mpsc::SyncSender<Vec<u8>>,
    errors: mpsc::Sender<String>,
) -> Result<Stream, String> {
    let dev = device(microphone, name)?;
    let fmt = if microphone {
        dev.default_input_config()
    } else {
        dev.default_output_config()
    }
    .map_err(|e| e.to_string())?;
    fn build<T: SizedSample>(
        dev: &Device,
        cfg: cpal::StreamConfig,
        out: mpsc::SyncSender<Vec<u8>>,
        errors: mpsc::Sender<String>,
    ) -> Result<Stream, String>
    where
        f32: FromSample<T>,
    {
        let mut encoder = Encoder::default();
        let channels = cfg.channels as usize;
        let rate = cfg.sample_rate.0;
        dev.build_input_stream(
            &cfg,
            move |samples: &[T], _| {
                for frame in samples.chunks_exact(channels) {
                    let mono =
                        frame.iter().map(|&s| s.to_sample::<f32>()).sum::<f32>() / channels as f32;
                    encoder.push(mono, rate, |bytes| {
                        let _ = out.try_send(bytes);
                    });
                }
            },
            move |e| {
                let _ = errors.send(e.to_string());
            },
            None,
        )
        .map_err(|e| e.to_string())
    }
    let stream = match fmt.sample_format() {
        cpal::SampleFormat::F32 => build::<f32>(&dev, fmt.into(), out, errors),
        cpal::SampleFormat::I16 => build::<i16>(&dev, fmt.into(), out, errors),
        cpal::SampleFormat::U16 => build::<u16>(&dev, fmt.into(), out, errors),
        cpal::SampleFormat::I32 => build::<i32>(&dev, fmt.into(), out, errors),
        f => Err(format!("此麦克风格式暂不支持：{f}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

#[derive(Default)]
pub struct Mixer {
    speakers: BTreeMap<String, VecDeque<i16>>,
    phase: u64,
    current: f32,
}
impl Mixer {
    pub fn receive(&mut self, v: &Value) -> bool {
        let Some(id) = v["userId"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() < 256)
        else {
            return false;
        };
        let Some(data) = v["audioData"]
            .as_array()
            .filter(|a| !a.is_empty() && a.len() <= 32768 && a.len() % 2 == 0)
        else {
            return false;
        };
        if v["sampleRate"].as_u64().unwrap_or(u64::from(RATE)) != u64::from(RATE) {
            return false;
        }
        let raw: Option<Vec<u8>> = data
            .iter()
            .map(|b| u8::try_from(b.as_u64()?).ok())
            .collect();
        let Some(raw) = raw else {
            return false;
        };
        self.receive_pcm(id, &raw)
    }
    pub fn receive_pcm(&mut self, id: &str, raw: &[u8]) -> bool {
        if raw.is_empty() || raw.len() > 32768 || !raw.len().is_multiple_of(2) {
            return false;
        }
        self.speakers.retain(|_, q| !q.is_empty());
        if self.speakers.len() >= 32 && !self.speakers.contains_key(id) {
            return false;
        }
        let q = self.speakers.entry(id.into()).or_default();
        q.extend(
            raw.as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(i16::from_le_bytes),
        );
        let drop = q.len().saturating_sub(RATE as usize);
        q.drain(..drop);
        true
    }
    fn next(&mut self, rate: u32) -> f32 {
        self.phase += u64::from(RATE);
        while self.phase >= u64::from(rate) {
            self.phase -= u64::from(rate);
            let sum: i32 = self
                .speakers
                .values_mut()
                .filter_map(VecDeque::pop_front)
                .map(i32::from)
                .sum();
            self.current = (sum as f32 / 32768.).clamp(-1., 1.);
        }
        self.current
    }
}
pub fn speaker(
    name: &str,
    mix: Arc<Mutex<Mixer>>,
    errors: mpsc::Sender<String>,
) -> Result<Stream, String> {
    let dev = device(false, name)?;
    let fmt = dev.default_output_config().map_err(|e| e.to_string())?;
    fn build<T: SizedSample + FromSample<f32>>(
        dev: &Device,
        cfg: cpal::StreamConfig,
        mix: Arc<Mutex<Mixer>>,
        errors: mpsc::Sender<String>,
    ) -> Result<Stream, String> {
        let channels = usize::from(cfg.channels);
        let rate = cfg.sample_rate.0;
        dev.build_output_stream(
            &cfg,
            move |samples: &mut [T], _| {
                if let Ok(mut mix) = mix.try_lock() {
                    for frame in samples.chunks_exact_mut(channels) {
                        frame.fill(T::from_sample(mix.next(rate)));
                    }
                } else {
                    samples.fill(T::from_sample(0.));
                }
            },
            move |e| {
                let _ = errors.send(e.to_string());
            },
            None,
        )
        .map_err(|e| e.to_string())
    }
    let stream = match fmt.sample_format() {
        cpal::SampleFormat::F32 => build::<f32>(&dev, fmt.into(), mix, errors),
        cpal::SampleFormat::I16 => build::<i16>(&dev, fmt.into(), mix, errors),
        cpal::SampleFormat::U16 => build::<u16>(&dev, fmt.into(), mix, errors),
        cpal::SampleFormat::I32 => build::<i32>(&dev, fmt.into(), mix, errors),
        f => Err(format!("此输出设备格式暂不支持：{f}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn room_pcm_round_trip_and_invalid_frame() {
        let mut encoder = Encoder::default();
        let mut frames = Vec::new();
        for _ in 0..PACKET * 3 {
            encoder.push(-0.5, 48000, |b| frames.push(b));
        }
        assert_eq!(frames.len(), 1);
        let mut mix = Mixer::default();
        let envelope =
            serde_json::json!({"userId":"fixture","audioData":frames[0],"sampleRate":RATE});
        assert!(mix.receive(&envelope));
        assert_eq!(mix.next(RATE), -0.5);
        assert!(!mix.receive(&serde_json::json!({"userId":"fixture","audioData":[1,256]})));
    }
}
