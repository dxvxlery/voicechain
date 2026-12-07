use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineError {
    DeviceNotFound(String),
    DeviceBusy(String),
    ExclusiveNotAllowed(String),
    FormatUnsupported(String),
    Disconnected(String),
    Asio(String),
    /// Устройство или драйвер перестали отдавать/забирать звук.
    Stalled(String),
    /// Паника в звуковом потоке: имя потока и текст паники.
    Internal(String),
    Os { context: &'static str, code: i32 },
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::DeviceNotFound(n) => write!(
                f,
                "Устройство «{n}» не найдено — возможно, оно отключено. Выбери другое в настройках."
            ),
            EngineError::DeviceBusy(n) => write!(
                f,
                "«{n}» занято другой программой (монопольный режим или ASIO) — закрой её или выбери общий режим."
            ),
            EngineError::ExclusiveNotAllowed(n) => write!(
                f,
                "Windows не разрешает монопольный режим для «{n}». Включи «Разрешить приложениям использовать устройство в монопольном режиме» в свойствах устройства или выбери общий режим."
            ),
            EngineError::FormatUnsupported(n) => write!(
                f,
                "«{n}» не поддерживает подходящий формат звука в этом режиме. Попробуй общий режим."
            ),
            EngineError::Disconnected(n) => {
                write!(f, "«{n}» отключилось. Подключи его снова или выбери другое устройство.")
            }
            EngineError::Asio(m) => write!(f, "ASIO: {m}"),
            EngineError::Stalled(n) => write!(f, "«{n}» не отвечает больше 2 секунд."),
            EngineError::Internal(m) => write!(f, "Внутренний сбой звукового потока: {m}."),
            EngineError::Os { context, code } => write!(
                f,
                "Ошибка звуковой системы Windows ({context}, код 0x{:08X}).",
                *code as u32
            ),
        }
    }
}

impl std::error::Error for EngineError {}
