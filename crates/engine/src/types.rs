use crate::error::EngineError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub channels: u16,
    pub sample_rate: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ShareMode {
    Shared,
    Exclusive,
}

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub input_id: Option<String>,
    pub input_channel: Option<u16>,
    pub monitor_id: Option<String>,
    pub cable_id: Option<String>,
    pub mode: ShareMode,
    pub buffer_frames: u32,
    /// Если задано — микрофон и наушники идут через ASIO, а input_id/monitor_id/mode не используются.
    pub asio: Option<AsioConfig>,
}

#[derive(Clone, Debug)]
pub struct AsioConfig {
    pub driver: String,
    /// Номер входа (с нуля).
    pub input_channel: u16,
    /// Первый канал стереопары для наушников (с нуля).
    pub output_channel: u16,
}

/// Что движок узнал у запущенного драйвера ASIO.
#[derive(Clone, Debug, Default)]
pub struct AsioInfo {
    pub driver: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub buffer_frames: u32,
    pub min_buffer: u32,
    pub max_buffer: u32,
    pub sample_rate: u32,
}

pub trait Processor: Send + 'static {
    fn prepare(&mut self, sample_rate: u32, max_block: usize);
    fn process(&mut self, buf: &mut [f32]);
    fn latency_samples(&self) -> usize;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MetersSnapshot {
    pub input_peak_db: f32,
    pub input_rms_db: f32,
    pub input_clip: bool,
    pub monitor_peak_db: f32,
    pub cable_peak_db: f32,
    pub xruns: u32,
    pub latency_in_ms: f32,
    pub latency_out_ms: f32,
    pub latency_process_ms: f32,
    pub cable_latency_ms: f32,
    pub sample_rate: u32,
    pub period_frames: u32,
    pub callback_load: f32,
    /// The slowest callback since the previous snapshot, as a share of the period (1.0 = late).
    pub callback_load_peak: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceRole {
    Input,
    Monitor,
    Cable,
}

#[derive(Debug)]
pub enum EngineEvent {
    DeviceLost(DeviceRole),
    DevicesChanged,
    Error(EngineError),
    /// Необязательная часть (кабель) не заработала или отказала на ходу; основной звук идёт дальше.
    Warning(EngineError),
    /// Движок нужно перезапустить с теми же настройками: драйвер ASIO попросил (сменили буфер или
    /// частоту в его панели) или сменилось устройство Windows по умолчанию, на котором мы работаем.
    Reset,
}
