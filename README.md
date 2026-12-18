# VoiceChain

Обработка голоса в реальном времени для Windows: микрофон проходит через цепочку модулей
(шумоподавление, эквалайзер, де-эссер, компрессоры, лимитер и др.) и уходит в виртуальный
аудиокабель, откуда его берут Discord, OBS, Zoom и т.п. Есть встроенные пресеты и мастер
настройки под голос пользователя.

## Требования

- Windows 10 или новее (x64).
- Виртуальный аудиокабель, например [VB-Cable](https://vb-audio.com/Cable/): VoiceChain пишет в его вход,
  программы слушают его выход как микрофон.
- Необязательно: ASIO-драйвер звуковой карты — для минимальной задержки (иначе WASAPI).

## Сборка и запуск

Интерфейс нативный, на GPUI (без WebView). Сборка идёт в Docker-образе `voicechain-dev`
(Linux, кросс-компиляция под `x86_64-pc-windows-gnu`):

```powershell
docker build -t voicechain-dev -f docker/dev.Dockerfile docker
docker run --rm --memory 6g -v "${PWD}:/work" -w /work -v voicechain-cargo:/usr/local/cargo/registry -v voicechain-target:/target -e CARGO_TARGET_DIR=/target -e GPUI_SHADERS_DIR=/work/tools/gpui-shaders voicechain-dev:latest cargo build --release -p voicechain-desktop --target x86_64-pc-windows-gnu -j 4
```

Готовый `voicechain.exe` лежит в томе `voicechain-target` (`/target/x86_64-pc-windows-gnu/release/`).
Шейдеры GPUI заранее скомпилированы в `tools/gpui-shaders` (пересборка: `tools/gpui-shaders/build.sh`).

## CI

Сборки в GitHub Actions запускаются только вручную (Actions → workflow → Run workflow):

- **Build Windows** — собирает `voicechain.exe` (кросс-компиляция на Linux, как в Docker) и кладёт его в артефакты; если указать тег, создаёт релиз с exe.
- **Tests** — тесты `dsp`, `bridge`, `analysis`, `chainstate` на Linux; флаг `long` добавляет долгие тесты качества DSP.

Сборок под Linux и macOS нет: звуковой движок пока есть только для Windows (WASAPI и ASIO).

## Крейты

- `crates/dsp` (`voicechain-dsp`) — модули обработки и цепочка `Chain`; без аллокаций в аудиопотоке.
- `crates/analysis` (`voicechain-analysis`) — анализ голоса: спектр, громкость, высота тона, профиль и план настройки для мастера.
- `crates/chainstate` (`voicechain-chainstate`) — цепочка глазами пользователя: настройки в единицах UI, проверка, встроенные пресеты, макросы быстрой настройки, перевод в параметры DSP и сессия правки (`session`: отмена, A/B, стойка, соло — окно только рисует её). Без ввода-вывода, тестируется на любой ОС.
- `crates/bridge` (`voicechain-bridge`) — lock-free кольцевой буфер и ресемплер, компенсирующий расхождение тактовых частот устройств.
- `crates/engine` (`voicechain-engine`) — аудиодвижок Windows: захват и вывод через WASAPI и ASIO, управление и индикаторы.
- `app/desktop` (`voicechain-desktop`) — приложение: `core` (настройки, пресеты, звук, анализ для экрана), `system` (трей, автозапуск, горячие клавиши, единственный экземпляр), `ui` (окно на GPUI).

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
