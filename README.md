# VoiceChain

Обработка голоса в реальном времени для Windows: микрофон проходит через цепочку модулей
(шумоподавление, эквалайзер, де-эссер, компрессоры, лимитер и др.) и уходит в виртуальный
аудиокабель, откуда его берут Discord, OBS, Zoom и т.п. Есть встроенные пресеты и мастер
настройки под голос пользователя.

## Требования

- Windows 10 или новее (x64).
- WebView2 Runtime (в Windows 11 уже есть; установщик скачает его при необходимости).
- Виртуальный аудиокабель, например [VB-Cable](https://vb-audio.com/Cable/): VoiceChain пишет в его вход,
  программы слушают его выход как микрофон.
- Необязательно: ASIO-драйвер звуковой карты — для минимальной задержки (иначе WASAPI).

## Сборка и запуск

Нужны Rust (stable, MSVC) и Tauri CLI v2:

```powershell
cargo install tauri-cli --version "^2"
cargo tauri dev      # запуск для разработки
cargo tauri build    # установщик NSIS в target/release/bundle/nsis/
```

Интерфейс — обычные HTML/JS из `app/ui` (`frontendDist: ../ui`), сборщик фронтенда не нужен.
Без Tauri CLI приложение запускается и так: `cargo run -p voicechain-app`.

## Крейты

- `crates/dsp` (`voicechain-dsp`) — модули обработки и цепочка `Chain`; без аллокаций в аудиопотоке.
- `crates/analysis` (`voicechain-analysis`) — анализ голоса: спектр, громкость, высота тона, профиль и план настройки для мастера.
- `crates/chainstate` (`voicechain-chainstate`) — цепочка глазами пользователя: настройки в единицах UI, проверка, встроенные пресеты, перевод в параметры DSP. Без ввода-вывода, тестируется на любой ОС.
- `crates/bridge` (`voicechain-bridge`) — lock-free кольцевой буфер и ресемплер, компенсирующий расхождение тактовых частот устройств.
- `crates/engine` (`voicechain-engine`) — аудиодвижок Windows: захват и вывод через WASAPI и ASIO, управление и индикаторы.
- `app/src-tauri` (`voicechain-app`) — приложение Tauri 2: команды для UI, настройки, пресеты, трей, автозапуск, горячие клавиши.

## Тесты

```powershell
cargo test --workspace
```

`scripts/docker-test.ps1` прогоняет тесты `voicechain-dsp` (включая долгие `--ignored` в release) в Docker-контейнере Linux.

## Измерения (`tools/measure`)

Сравнение цепочки с эталонным процессором «чёрным ящиком» (Python, нужны `numpy` и `scipy`):

1. `python tools/measure/make_test_signal.py` — тестовый сигнал `measure_in.wav` и карта сегментов `measure_in.json`
   (положить в `samples/`).
2. Прогнать `measure_in.wav` через эталон, а через VoiceChain — офлайн-рендером:
   `cargo run --release -p voicechain-chainstate --example render -- <in.wav> <out.wav> <пресет> [вх_дБ] [вых_дБ] [модуль]`.
3. `python tools/measure/analyze.py measure_in.wav A.wav [B.wav]` — измерения и разница B − A.
4. `python tools/measure/tune.py <эталон.wav> <модуль> <вх_дБ> <вых_дБ> [ключ=json ...]` — подбор значений модуля
   относительно `docs/research/audition-vox.chain-preset.json`. Рендер идёт в Docker-образе `voicechain-dev`
   (`docker build -t voicechain-dev -f docker/dev.Dockerfile docker`) и ожидает собранный
   `/target/release/examples/render` в томе `voicechain-target`:

   ```powershell
   docker run --rm -v "${PWD}:/work" -w /work -v voicechain-target:/target -e CARGO_TARGET_DIR=/target `
       voicechain-dev cargo build --release -p voicechain-chainstate --example render
   ```
