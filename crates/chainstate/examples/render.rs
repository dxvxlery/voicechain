//! Offline render of a WAV through the chain, for comparing with other processors.
//!
//! `render <in.wav> <out.wav> <preset> [input_gain_db] [output_gain_db] [only_module]`, where
//! `<preset>` is a built-in chain name or a path to a chain preset JSON (`{"values": {...}}` as
//! saved by the app); `only_module` (e.g. `mb`) switches every other module off. The output gain
//! sits before the limiter. The input must be mono 32-bit float; the output keeps its format.

use std::fs;

use serde_json::Value;
use voicechain_chainstate::presets::builtin_chain;
use voicechain_chainstate::{ChainState, Solo, MODULES};
use voicechain_dsp::Chain;

const BLOCK: usize = 128;

fn read_wav(path: &str) -> (u32, Vec<f32>) {
    let data = fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    assert!(&data[..4] == b"RIFF" && &data[8..12] == b"WAVE", "{path}: not a WAV");
    let u16_at = |p: usize| u16::from_le_bytes([data[p], data[p + 1]]);
    let u32_at = |p: usize| u32::from_le_bytes([data[p], data[p + 1], data[p + 2], data[p + 3]]);
    let (mut pos, mut rate, mut samples) = (12, 0, None);
    while pos + 8 <= data.len() {
        let size = u32_at(pos + 4) as usize;
        let body = pos + 8;
        match &data[pos..pos + 4] {
            b"fmt " => {
                let (tag, ch, bits) = (u16_at(body), u16_at(body + 2), u16_at(body + 14));
                assert!(tag == 3 && ch == 1 && bits == 32, "{path}: need mono 32-bit float");
                rate = u32_at(body + 4);
            }
            b"data" => {
                let raw = &data[body..(body + size).min(data.len())];
                samples = Some(raw.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect());
            }
            _ => {}
        }
        pos = body + size + (size & 1);
    }
    (rate, samples.expect("no data chunk"))
}

fn write_wav(path: &str, rate: u32, x: &[f32]) {
    let data: Vec<u8> = x.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut out = Vec::with_capacity(data.len() + 44);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    for v in [3u16, 1] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 4).to_le_bytes());
    for v in [4u16, 32] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    fs::write(path, out).unwrap_or_else(|e| panic!("{path}: {e}"));
}

fn load_chain(preset: &str) -> ChainState {
    if preset.ends_with(".json") {
        let file: Value = serde_json::from_str(&fs::read_to_string(preset).expect("preset file")).expect("preset JSON");
        let c: ChainState = serde_json::from_value(file["values"].clone()).expect("chain values");
        let (c, rejected) = c.sanitize();
        assert!(rejected.is_empty(), "rejected: {rejected:?}");
        c
    } else {
        builtin_chain(preset).expect("built-in preset")
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    assert!(args.len() >= 4, "usage: render <in.wav> <out.wav> <preset|file.json> [input_gain_db] [output_gain_db] [only_module]");
    let num = |i: usize| args.get(i).map_or(0.0, |s| s.parse::<f32>().expect("gain in dB"));
    let (rate, mut x) = read_wav(&args[1]);
    let mut state = load_chain(&args[3]);
    if let Some(only) = args.get(6) {
        for (id, _) in MODULES {
            if id != only {
                state.set_enabled(id, false).expect("module id");
            }
        }
    }
    let mut params = state.to_dsp(Solo::default());
    params.input_gain_db = num(4);
    params.output_gain_db = num(5);
    let mut chain = Chain::new(rate as f32);
    chain.set_params(&params);
    chain.reset();
    for block in x.chunks_mut(BLOCK) {
        chain.process(block);
    }
    write_wav(&args[2], rate, &x);
    eprintln!("{} s, latency {} samples", x.len() / rate as usize, chain.latency_samples());
}
