# Обработка голоса в фирменных приложениях производителей микрофонов/интерфейсов и стрим-микшерах (RØDE, BEACN, GoXLR, Shure, Elgato, Focusrite, UA)

Состояние на 12.2026. Источники в основном официальные (руководства, страницы продуктов, статьи поддержки) и обзоры. Многие страницы rode.com, support.focusrite.com и pubs.shure.com рендерятся через JS или отдают 403/циклы редиректов, поэтому часть фактов по RØDE и Shure взята из поисковых выдержек этих же официальных страниц. Где так, это отмечено. Руководство Vocaster Hub v1.3 (2022) прочитано целиком из PDF; это самый подробный найденный первоисточник, с реальной таблицей параметров пресетов.

Сводка по продуктам (факты, подробности и ссылки ниже):

| Продукт | Цепочка (что есть) | Где DSP | Мониторинг с обработкой | Авто-уровень |
|---|---|---|---|---|
| RØDE NT-USB+/XDM-100/RØDECaster (Central/Connect/Unify) | HPF, gate, de-esser (RØDECaster), compressor, APHEX Aural Exciter, Big Bottom; на RØDECaster ещё Master Compellor на выходе | в устройстве (Unify: «advanced DSP» только у USB-C микрофонов RØDE) | не нашёл явного подтверждения | не нашёл (пробел) |
| BEACN Mic / Mix (BEACN App) | noise suppressor (Adaptive/Snapshot), expander/gate, compressor, de-esser, 8-полосный EQ, exciter, bass enhance | в микрофоне | заявлено <5 мс, джек 3,5 мм на микрофоне | нет данных |
| TC-Helicon GoXLR | gate, compressor, de-esser (одна ручка), EQ (bass/treble или «графический» в экспертном режиме), voice FX: reverb, echo, pitch, gender, megaphone, robot, hardtune | в устройстве (вывод, см. ниже) | нет данных | нет мастера; ручной совет для порога |
| Shure MV7+/MV7i/MV6 (MOTIV Mix) | Auto Level (по умолчанию) или ручной gain + compressor + limiter, HPF, Tone (Dark/Natural/Bright, бас/верх), Real-time Denoiser, Digital Popper Stopper, Voice Isolation, reverb | в микрофоне | MV7/MV7i: 3,5 мм без задержки | Auto Level Mode (Near/Far) |
| Elgato Wave:3 / Wave MK.2 (Wave Link) | Clipguard (первая ступень Wave FX), далее DSP и микширование, второй лимитер в конце | в устройстве (32-bit float) | нет данных | только цифровой gain (MK.2) |
| Focusrite Vocaster (Vocaster Hub) | Enhance: HPF → Compressor → 3-полосный EQ | в устройстве (вывод) | нет данных | Auto Gain 10 с, цели −18/−12/−9 dBFS |
| Focusrite Scarlett 4th Gen | Auto Gain + Clip Safe (без «Enhance») | в устройстве | — | Auto Gain около 10 с, ≈ −18 dBFS |
| UA Volt (Vintage, 76 Comp) / Apollo (Unison) | Volt: аналоговые «Vintage» и 76-компрессор; Apollo: Unison-модели предусилителей + плагины UAD | Volt: аналог; Apollo: DSP в устройстве | Volt: да, direct monitoring уже с Vintage/76; Apollo: мониторинг через плагины в Console | — |

## 1. Цепочки обработки и их порядок; типичные значения по умолчанию для речи

### Takeaway
Единственный производитель, который явно документирует порядок и числа, это Focusrite Vocaster: HPF 80 Гц → компрессор (−22 dB, 4:1, атака 10 мс, релиз 30 мс, make-up +5 dB) → 3-полосный EQ ±6 dB. У RØDE, BEACN и GoXLR набор блоков известен, но порядок официально не опубликован (порядок блоков в интерфейсе не равен порядку обработки). Общий набор для речи у всех: HPF, гейт/экспандер (или ИИ-шумодав), компрессор, де-эссер, EQ, «улучшайзер» (exciter/bass enhance), лимитер или защита от клиппинга на конце.

### Cited Findings

**Focusrite Vocaster (Vocaster Hub, руководство v1.3, 2022)**
- Enhance применяет три эффекта в таком порядке: High-Pass Filter → Compressor → Three-Band EQ — [Vocaster Hub User Guide v1.3](https://fael-downloads-prod.focusrite.com/customer/prod/downloads/vocaster_hub_user_guide_v1.3_en.pdf)
- Параметры пресетов (таблица «Enhance Presets' Parameters») — [там же](https://fael-downloads-prod.focusrite.com/customer/prod/downloads/vocaster_hub_user_guide_v1.3_en.pdf):

| Пресет | HPF | Band 1 (f / Q / gain) | Band 2 | Band 3 | Компрессор (thr / ratio / att / rel / gain) |
|---|---|---|---|---|---|
| Clean | 80 Гц | 135 Гц / 0.6 / −2 dB | 2 кГц / 0.6 / +2 dB | 7 кГц / 1.2 / +2 dB | −22 dB / 4:1 / 10 мс / 30 мс / +5 dB |
| Warm | 80 Гц | 135 Гц / 0.8 / −1 dB | 450 Гц / 0.7 / +2.5 dB | 2.5 кГц / 0.5 / −1 dB | то же |
| Bright | 80 Гц | 500 Гц / 0.6 / −2 dB | 2 кГц / 0.6 / +3 dB | 11 кГц / 1.0 / +3 dB | то же |
| Radio | 80 Гц | 100 Гц / 1 / +2.5 dB | 1 кГц / 1.5 / −1.5 dB | 6 кГц / 1.15 / +1.5 dB | то же |

- Отдельная «Rumble Reduction» (HPF): None = Off, Low = 60 Гц, High = 80 Гц — [Vocaster Hub User Guide v1.3](https://fael-downloads-prod.focusrite.com/customer/prod/downloads/vocaster_hub_user_guide_v1.3_en.pdf)
- EQ-слайдеры Bass/Mid/Treble режут и поднимают в пределах ±6 dB; частота и Q полос зависят от выбранного пресета — [там же](https://fael-downloads-prod.focusrite.com/customer/prod/downloads/vocaster_hub_user_guide_v1.3_en.pdf)
- Устройство хранит правки пресета после выключения питания (настройки живут в железе) — [там же](https://fael-downloads-prod.focusrite.com/customer/prod/downloads/vocaster_hub_user_guide_v1.3_en.pdf)

**RØDE (NT-USB+, NT-USB Mini, RØDECaster Pro II/Duo, Unify, Connect)**
- В NT-USB+ встроены Revolution Preamp и APHEX DSP: high-pass filter, noise gate, compressor, Aural Exciter, Big Bottom. Обработку можно включить через RØDE Central (тогда она работает в любом приложении), через RØDE Connect (сохраняет настройки в микрофон, они действуют и после отключения) и через RØDE Reporter — [RØDE: Introducing the NT-USB+](https://rode.com/en-us/about/news-info/introducing-the-nt-usbplus-professional-usb-microphone); [ProVideo Coalition](https://www.provideocoalition.com/rode-launches-nt-usb-condenser-studio-microphone-with-dsp-inside/) (по поисковым выдержкам)
- RØDE Connect + NT-USB Mini: compressor, noise gate, Aural Exciter и Big Bottom. При назначении микрофона на канал в Setup Assistant все четыре включаются автоматически, каждый можно отключить в микшере — [RØDE Connect Audio Processing Explained](https://rode.com/about/news-info/RODE-Connect-Audio-Processing-Explained) (по поисковой выдержке)
- RØDECaster Pro II: в «Effects Edit Mode» доступны HPF, noise gate, de-esser, compressor, Aural Exciter, Big Bottom. Отдельно есть Master Compellor на весь выход Main Mix («склеить» каналы) — [RØDECaster Pro II: How to Use the On-board Processing](https://rode.com/user-guides/rodecaster-pro-ii/how-to-use-the-on-board-processing) (по поисковой выдержке)
- Unify: compressor, noise gate, high-pass filter, Aural Exciter, Big Bottom. Набор зависит от DSP конкретного микрофона, «advanced DSP» есть только у USB-C микрофонов RØDE — [Tom's Hardware: RØDE X XCM-50](https://www.tomshardware.com/reviews/rode-x-xcm-50-review-solidly-streamer-ready); [RØDE Unify](https://rode.com/en-us/apps/unify)
- В руководстве Unify блоки идут в интерфейсе как gate → compressor → exciter, но это раскладка UI, а не подтверждённый порядок сигнала — [RØDE Unify: Audio Processing](https://rode.com/user-guides/unify/audio-processing) (по поисковой выдержке)

**BEACN Mic / BEACN App**
- Встроенный DSP: 8-полосный EQ, compressor, expander/gate, de-esser, exciter, bass enhance, noise suppression — [ComicBook.com review](https://comicbook.com/gear/review/beacn-mic-mix-create-studio-mic-stand-review/)
- Компрессор BEACN: Simple mode (Threshold, Compress Amount, Make-up Gain) и Advanced mode (Threshold, Ratio, Attack, Release, Make-up). Рекомендуемый старт: Compress Amount 33%, порог такой, чтобы ослабление на речи было −3…−6 dB, make-up примерно равен среднему ослаблению. Пример ratio 4:1 — [BEACN Support: Understanding the Compressor](https://support.beacn.com/en-US/understanding-the-compressor-on-beacn-mic-281957)
- Шумодав в режимах Adaptive (непрерывно отслеживает шумовой пол) и Snapshot (фиксирует шумовой пол по нажатию) — [GameRant BEACN Mic review](https://gamerant.com/beacn-mic-review/)

**TC-Helicon GoXLR**
- Мик-обработка: gate, compressor, de-esser, EQ. В экспертном режиме EQ выглядит как графический эквалайзер, в простом режиме это Bass/Treble. У де-эссера нет расширенных параметров (одна ручка) — [GoXLR manual (manualshive)](https://manualshive.com/en/manual/tc-helicon/go-xlr/3824495?page=9) (по поисковой выдержке; сам сайт закрыт анти-бот защитой)
- Voice FX: reverb, echo, pitch, gender (сдвиг форманты), megaphone, robot, hardtune; 6 кнопок пресетов FX. Megaphone, Robot и Hardtune вынесены отдельными кнопками — [Adorama listing](https://www.adorama.com/tcgoxl.html); [Mixdown review](https://mixdownmag.com.au/reviews/recording-and-interfaces/reviewed-tc-helicon-go-xlr/)
- Ручки Reverb/Pitch/Echo/Gender ступенчатые, чтобы эффект можно было повторить — [Mixdown review](https://mixdownmag.com.au/reviews/recording-and-interfaces/reviewed-tc-helicon-go-xlr/)
- Эффекты стекуются в фиксированном порядке pitch → reverb → echo. Источник ангажирован (VoxBooster продаёт конкурирующий войсчейнджер), считать анекдотическим — [VoxBooster GoXLR guide](https://voxbooster.com/blog/goxlr-voice-changer)
- По словам одного покупателя, в GoXLR Mini есть EQ, gate и компрессор, но нет де-эссера (не официальная спецификация) — [Gear4music GoXLR Mini](https://gear4music.com/us/en/Recording-and-Computers/TC-Helicon-GoXLR-Mini/3R1T)

**Shure MV7+ / MV7i / MV6 (MOTIV Mix)**
- В таблице функций MOTIV Mix: Gain, Compressor и Limiter (ручные; MV7+, MV7i), Tone slider (бас/верх), High-pass filter, Reverb (MV7+, MV7i), Real-time Denoiser, Popper Stopper, Voice Isolation Technology, Auto-Gain/Auto-Level Mode (MV7+, MV6, MV7i). SmartGate и Preset Modes только у MV7i. Ячейки таблицы плохо читаются при извлечении текста — [Shure: Beginner's guide to audio mixing with MOTIV Mix](https://www.shure.com/en-US/insights/beginners-guide-to-audio-mixing-with-motiv-mix)
- Tone: Dark (больше низа), Natural (без изменений), Bright (больше разборчивости) — [MV7 user guide (lensrentals mirror)](https://www.lensrentals.com/product-assets/67348f44-b719-46e0-961c-454ba5411e12/MV7-user-guide.pdf) (по поисковой выдержке)
- В ручном режиме MV7 доступны 4 уровня компрессии и лимитер — [PopSci MV7 review](https://www.popsci.com/reviews/shure-mv7-review/)

**Elgato Wave (Clipguard)**
- Clipguard описан как первая ступень цепочки Wave FX. Лимитер 1 стоит сразу после gain, лимитер 2 после DSP и микширования, перед конвертацией в 24 бит. Внутри 32-bit float — [Elgato: What is Clipguard 2.0](https://www.elgato.com/ww/en/explorer/products/wave/what-is-clipguard-2-0/)

**Universal Audio**
- Volt «Vintage» (режим предусилителя) и «76 Compressor» сделаны в аналоге, на всех 8 аналоговых входах Volt 876. Плагины UAD-2 Volt не исполняет, поэтому Unison-моделей предусилителей у него нет — [Sound On Sound: UA Volt 876](https://www.soundonsound.com/reviews/universal-audio-volt-876)

### Inferences
- Сложившийся «канон» речевой цепочки в этих продуктах такой: HPF (60–80 Гц) → gate/expander или шумодав → компрессор (около 4:1, ослабление 3–6 dB) → де-эссер → EQ → exciter/bass enhancer → лимитер. Явно этот порядок подтверждён только для HPF → Comp → EQ у Vocaster и для «защиты от клиппинга до DSP + лимитер после микширования» у Elgato.
- У Vocaster компрессор стоит ДО эквалайзера, поэтому EQ-пресеты (например, +3 dB на 11 кГц в Bright) не трогают работу компрессора. Это сознательная простота, хотя многие звукорежиссёры ставят EQ до компрессора.
- Набор параметров у Vocaster одинаковый для всех пресетов (компрессор −22 dB/4:1/10/30/+5), различается только EQ. Значит, «характер голоса» у Focusrite задаётся одним EQ, а динамика общая.

### Gaps
- Официальный порядок блоков у RØDE (особенно где стоят Aural Exciter и Big Bottom относительно компрессора) и у BEACN найти не удалось.
- Числовые диапазоны и значения по умолчанию для gate/expander у RØDE, BEACN и GoXLR (threshold, attenuation, attack/release), а также частоты 8-полосного EQ BEACN и графического EQ GoXLR не найдены: PDF GoXLR зашифрован, manualshive блокирует ботов.
- Числа по шумодаву BEACN (глубина подавления, задержка алгоритма) не найдены.
- Antelope (Synergy Core/AFX) не исследовался: не хватило бюджета на поиск.

## 2. Как работают Auto Gain / Auto Level / Clip Safe / Clipguard

### Takeaway
Есть три подхода. (а) Одноразовая калибровка: Focusrite Auto Gain слушает ~10 с речи и ставит gain так, чтобы пики были около −6…−16 dB (Vocaster) или среднее около −18 dBFS (Scarlett 4th Gen), цель выбирается (−18/−12/−9 dBFS). (б) Непрерывное «умное» регулирование: Shure Auto Level, Clip Safe у Focusrite. (в) Защита на уровне АЦП: Elgato Clipguard (1.0 — запасной тракт с пониженным усилением; 2.0 — три АЦП на разной чувствительности, сшитые в один сигнал с динамическим диапазоном 135 dB, плюс два лимитера).

### Cited Findings
- Vocaster Auto Gain: нажать кнопку (на железе или в Hub), говорить обычно 10 секунд под таймер. Прибор измеряет уровень и ставит gain так, чтобы самые громкие места речи были около −6…−16 dB в записывающей программе. Отсчёт можно отменить — [Vocaster Hub User Guide v1.3](https://fael-downloads-prod.focusrite.com/customer/prod/downloads/vocaster_hub_user_guide_v1.3_en.pdf)
- Цели Auto Gain у Vocaster в Settings: Default −18 dBFS (подкаст в DAW), Stream −12 dBFS («чуть громче, для стрима»), Camera −9 dBFS (выход на камеру) — [там же](https://fael-downloads-prod.focusrite.com/customer/prod/downloads/vocaster_hub_user_guide_v1.3_en.pdf)
- Ручная рекомендация Focusrite: крутить gain так, чтобы на самой громкой речи метр начинал желтеть. Клип-индикатор (красная зона метра) держится до клика по нему — [там же](https://fael-downloads-prod.focusrite.com/customer/prod/downloads/vocaster_hub_user_guide_v1.3_en.pdf)
- Scarlett 4th Gen Auto Gain: «нажал, играешь 10 секунд», интерфейс выбирает gain с большим запасом — [Guitar Center: Focusrite Scarlett Gen 4](https://www.guitarcenter.com/riffs/product-demos/recording/focusrite-scarlett-gen-4)
- Scarlett 4th Gen: каждый вход анализирует сигнал несколько секунд и ставит gain так, чтобы уровень в среднем был около −18 dBFS. Цель можно поднять в Focusrite Control 2 (Settings > Device > Auto Gain Target). Есть многоканальный Auto Gain (2i2, 4i4, 16i16, 18i16, 18i20). Факт взят из японской версии статьи поддержки, перевод агрегатора — [Focusrite Support: Scarlett 4th Gen Multichannel Auto Gain](https://support.focusrite.com/hc/de/articles/21671741279762-Scarlett-4th-Gen-Multichannel-Auto-Gain)
- Clip Safe (Scarlett 4th Gen): следит за уровнем и автоматически снижает gain, чтобы не было клиппинга; работает и с ручной установкой. В тесте Production Expert он «уводил» gain от клиппинга на неожиданных пиках. Один обзор называет его лимитером с минимальным звуковым следом — [Production Expert: How safe is Focusrite Clip Safe](https://www.production-expert.com/production-expert-1/how-safe-is-focusrite-clip-safe?format=amp); [Sound On Sound: Scarlett 4th Gen](https://www.soundonsound.com/reviews/focusrite-scarlett-4th-gen)
- У Vocaster функции «Clip Safe» в руководстве Hub v1.3 нет, есть только клип-индикатор — [Vocaster Hub User Guide v1.3](https://fael-downloads-prod.focusrite.com/customer/prod/downloads/vocaster_hub_user_guide_v1.3_en.pdf)
- Shure Auto Level Mode: режим по умолчанию на MV7+, включается только через MOTIV-приложения. Регулирует gain по дистанции, громкости и «пространственному детектированию». В режиме Far даёт больше усиления при меньшем шуме, чем ручной режим. Near рассчитан на подкаст и голос. Выход из режима: удерживать Mute 2 с — [Shure MV7+ product page](https://shure.com/en-US/products/microphones/mv7); [Shure MV7 quick start / user guide (B&H mirror)](https://static.bhphoto.com/lit_files/738202.pdf) (по поисковым выдержкам)
- PopSci о MV7: выравнивание в авторежиме пригодно почти без доработки при монтаже — [PopSci MV7 review](https://www.popsci.com/reviews/shure-mv7-review/)
- Elgato Clipguard 1.0: параллельно основному идёт второй тракт с фиксированно меньшим усилением, прибор переключается на него, когда основной вот-вот клипнет (реакция на клиппинг) — [Elgato: What is Clipguard 2.0](https://www.elgato.com/ww/en/explorer/products/wave/what-is-clipguard-2-0/)
- Elgato Clipguard 2.0: три АЦП одновременно (low/mid/high gain), их выходы сшиваются в один сигнал с динамическим диапазоном 135 dB. Обработка в 32-bit float, выход 24 бит. Лимитер 1 после gain (динамически снижает усиление на резких выбросах), лимитер 2 после DSP и микширования. Gain только цифровой через Wave Link 3.0, без аналоговой ручки. Если отключить Clipguard в Wave Link, лимитер 1 обходится. Устройства: Wave:3 MK.2, Wave XLR MK.2, Wave XLR Pro, XLR Dock MK.2; 1.0 остаётся на оригинальных Wave:3/Wave XLR/XLR Dock — [Elgato: What is Clipguard 2.0](https://www.elgato.com/ww/en/explorer/products/wave/what-is-clipguard-2-0/) (маркетинговая статья, независимо не проверено)
- GoXLR не имеет мастера калибровки. Руководство советует говорить в микрофон и медленно опускать порог компрессора сверху; порог гейта ставить чуть выше окружающего шума, но так, чтобы голос его открывал — [GoXLR manual (manualshive)](https://manualshive.com/en/manual/tc-helicon/go-xlr/3824495?page=9) (по поисковой выдержке)

### Inferences
- Для программного продукта воспроизводим только подход (а) и программный аналог (б). Аналог Clipguard 2.0 требует нескольких АЦП в железе, программно его не повторить. Ближайшая замена в софте — быстрый лимитер сразу после входного gain и второй лимитер на выходе (ровно архитектура «Limiter 1/Limiter 2» у Elgato).
- Разница целей Focusrite говорит сама за себя: «пики −6…−16 dB» на Vocaster и «среднее ≈ −18 dBFS» на Scarlett — это две разные метрики (peak и average). Для калибровочного мастера разумно измерять и пик, и RMS/LUFS и показывать пользователю цель по выбранному сценарию (запись/стрим/камера).
- Пресеты целей Vocaster (−18/−12/−9) — готовая и понятная модель «сценариев» для VoiceChain.

### Gaps
- Внутренний алгоритм Shure Auto Level (скорость, есть ли лимитер, как устроено «пространственное детектирование») не опубликован.
- Пороги Clip Safe (на сколько dB ниже 0 dBFS срабатывает, скорость отпускания gain) не найдены.
- Фиксированное смещение запасного тракта Clipguard 1.0 (часто называют около −24 dB) официально не подтверждено, в найденных источниках числа нет.
- Есть ли «Intelligent/Auto Gain» в RØDE Central/Unify для USB-микрофонов, найти не удалось.

## 3. Однокнопочные макросы («Enhance», «Voice character», VoxLab) и во что они раскладываются

### Takeaway
Все крупные игроки прячут цепочку за 1–3 ручками и пресетами, а подробный режим держат отдельно. Focusrite Enhance = 4 пресета (Clean/Warm/Bright/Radio) плюс один слайдер «Compress» (порог и make-up вместе) плюс три EQ-слайдера. RØDECaster VoxLab = Depth/Sparkle/Punch, каждая ручка двигает несколько параметров в нескольких процессорах. BEACN Simple mode = 3 ручки компрессора с «Compress Amount». Shure = Tone Dark/Natural/Bright плюс Auto Level. GoXLR = простой и экспертный режимы, FX-пресеты на 6 кнопках.

### Cited Findings
- Vocaster «Compress» — комбинированный контрол порога и make-up gain: при увеличении порог опускается, а make-up растёт так, чтобы уровень на выходе совпадал с входом — [Vocaster Hub User Guide v1.3](https://fael-downloads-prod.focusrite.com/customer/prod/downloads/vocaster_hub_user_guide_v1.3_en.pdf)
- Vocaster Enhance: пресет выбирается из списка, правки накладываются поверх, кнопка Reset возвращает настройки пресета — [там же](https://fael-downloads-prod.focusrite.com/customer/prod/downloads/vocaster_hub_user_guide_v1.3_en.pdf)
- RØDECaster Pro II / Duo VoxLab: Depth (тонко усиливает низ, «богаче и плотнее бас»), Sparkle (яркость и детали, присутствие и разборчивость), Punch (лёгкая компрессия ради разборчивого естественного голоса, плюс подстраивает noise gate против фона). Каждая ручка меняет несколько параметров нескольких процессоров — [RØDECaster Pro II: On-board Processing](https://rode.com/user-guides/rodecaster-pro-ii/how-to-use-the-on-board-processing); [RØDECaster Duo: On-board Processing](https://rode.com/en-gb/user-guides/rodecaster-duo/using-the-on-board-processing) (по поисковым выдержкам; заголовки на странице перепутаны)
- BEACN Simple mode: Threshold, Compress Amount, Make-up Gain; Advanced добавляет Ratio, Attack, Release — [BEACN Support](https://support.beacn.com/en-US/understanding-the-compressor-on-beacn-mic-281957)
- BEACN шумодав: Adaptive или Snapshot — [GameRant](https://gamerant.com/beacn-mic-review/)
- Shure Tone: Dark/Natural/Bright (MV7); в MOTIV Mix это Tone slider для баса и верха — [MV7 user guide](https://www.lensrentals.com/product-assets/67348f44-b719-46e0-961c-454ba5411e12/MV7-user-guide.pdf); [Shure MOTIV Mix guide](https://www.shure.com/en-US/insights/beginners-guide-to-audio-mixing-with-motiv-mix)
- GoXLR: простой режим EQ (Bass/Treble) и экспертный (графический EQ), де-эссер на одной ручке, 6 кнопок FX-пресетов — [GoXLR manual (manualshive)](https://manualshive.com/en/manual/tc-helicon/go-xlr/3824495?page=9); [Adorama](https://www.adorama.com/tcgoxl.html)
- RØDE Connect: при назначении NT-USB Mini на канал процессоры включаются автоматически, «по умолчанию всё включено» — [RØDE Connect Audio Processing Explained](https://rode.com/about/news-info/RODE-Connect-Audio-Processing-Explained) (по поисковой выдержке)

### Inferences
- Механика макросов везде одна: один нормированный ползунок управляет несколькими связанными параметрами по заранее заданной кривой (у Focusrite: порог↓ + make-up↑; у RØDE Punch: компрессор + гейт). Для VoiceChain это означает: делать макросы как таблицы соответствия «макро → параметры модулей», а не как отдельные DSP-блоки.
- Названия у всех примерно совпадают: «тепло/низ» (Warm, Depth, Dark, Big Bottom), «яркость/присутствие» (Bright, Sparkle, Exciter), «плотность» (Punch, Compress), «радио» (Radio). Это и есть пользовательский словарь, который стоит повторить.

### Gaps
- Точная раскладка VoxLab (какие параметры Big Bottom/Exciter/Compressor/Gate и по какой кривой двигает каждая ручка) RØDE не публикует.
- Что делает «Voice character» / пресеты голоса в RØDE Unify и RØDE Central, найти не удалось: страницы рендерятся через JS.
- Содержимое «Preset Modes» Shure MV7i не найдено.

## 4. Что считается «эфирным/дорогим» звуком (APHEX, exciter BEACN и др.)

### Takeaway
Ощущение «дорогого» голоса во всех этих продуктах продаёт психоакустическое обогащение гармониками: APHEX Aural Exciter (синтез высоких гармоник плюс фазовый сдвиг, 1975) и Big Bottom (динамическое формирование баса 20–120 Гц без роста пиков, 1992), у BEACN свои exciter и bass enhance. Плюс многоступенчатая динамика вроде APHEX Compellor (медленный leveler + компрессор + пиковый лимитер). RØDE прямо продаёт это как «легендарную обработку APHEX».

### Cited Findings
- Aural Exciter (1975): добавляет фазовый сдвиг и музыкально связанные синтезированные гармоники; в отличие от EQ создаёт новые ВЧ-гармоники (Transient Discriminate Harmonics Generator, патент Aphex) — [Wikipedia: Exciter (effect)](https://en.wikipedia.org/wiki/Exciter_(effect)); [Sound On Sound: Aphex Model 204](https://www.soundonsound.com/reviews/aphex-model-204)
- Big Bottom (добавлен в 1992): низкочастотный аналог Exciter, динамически формирует бас в диапазоне 20–120 Гц и повышает восприятие низа без роста максимального пика. В Model 204 его компрессор построен на оптическом элементе, обработанный сигнал подмешивается к необработанному (параллельная схема) — [Sound On Sound: Aphex Model 204](https://www.soundonsound.com/reviews/aphex-model-204); [Wikipedia: Aphex Systems](https://en.wikipedia.org/wiki/Aphex_Systems)
- RØDE об NT-USB+: Aural Exciter добавляет высокие гармоники ради «присутствия и блеска», Big Bottom даёт глубину и тело — [RØDE: Introducing NT-USB+](https://rode.com/en-us/about/news-info/introducing-the-nt-usbplus-professional-usb-microphone) (по поисковой выдержке)
- RØDE Connect: Exciter добавляет очень лёгкие гармонические искажения на ВЧ, Big Bottom добавляет гармоники на НЧ — [RØDE Connect Audio Processing Explained](https://rode.com/about/news-info/RODE-Connect-Audio-Processing-Explained) (по поисковой выдержке)
- APHEX Compellor (320/320A/320D): три взаимодействующих регулятора усиления. Частотно-зависимый leveler (высокий ratio около 20:1, медленные атака и релиз), компрессор (около 1.1:1–3:1, быстрее), лимитер (>30:1, ещё быстрее). Dynamic Release Computer в компрессоре задаёт релиз по «плотности» сигнала (отношению пик/среднее). «Verification gate» считает историческое среднее пиков и замораживает leveler и компрессор, когда текущий пик ниже среднего (паузы и тихие места не «подтягиваются»). Лимитер держит абсолютный потолок на 12 dB выше номинала, релиз 200 мс (по брошюре 320) — [manualsdir: Aphex 320D manual](https://www.manualsdir.com/manuals/599863/aphex-320d-compellor.html?page=22); [Radio World: Model 320D DRC](https://www.radioworld.com/?p=83331); [Aphex 320D brochure (Full Compass)](https://www.fullcompass.com/common/files/3695-Aphex320DBrochure.pdf) (по поисковым выдержкам; названия DRC в документах различаются: Release/Recovery)
- На RØDECaster Compellor работает как мастер-обработка на выходе Main Mix, а не на канале — [RØDECaster Pro II: On-board Processing](https://rode.com/user-guides/rodecaster-pro-ii/how-to-use-the-on-board-processing) (по поисковой выдержке)
- BEACN exciter «добавляет хрусткости верху», рядом de-esser и bass enhancer — [Tom's Hardware: BEACN Mic and Mix Create](https://www.tomshardware.com/reviews/beacn-mic-and-mix-create)
- Похвала BEACN в первую очередь за шумодав: Sweetwater называет его «поразительным» на вентиляторах ПК и кондиционере, Best Buy (Канада) отмечает Adaptive на шуме вентилятора — [Sweetwater BEACN Mic](https://www.sweetwater.com/store/detail/BeacnMicBk--beacn-mic-usb-c-dynamic-broadcast-microphone-dark); [Best Buy CA review](https://blog.bestbuy.ca/review/beacn-mic-and-mix-for-podcasting-review)
- Критика BEACN: «капризное» ПО на старте (копия обзора на netlify-домене, первоисточник не проверен); CGMagazine писал, что баги чинили к официальному релизу ПО — [Disestablishes (копия обзора)](https://disestablishes.netlify.app/post/beacn-mic-review-a-powerful-newcomer-let-down-by-software); [CGMagazine](https://www.cgmagonline.com/review/hardware/beacn-mic-review/) (анекдотично)
- UA Volt «Vintage» и 76-компрессор продаются как «винтажный характер» в аналоге и пишутся на диск безвозвратно — [Engadget Volt review](https://www.engadget.com/universal-audio-volt-2-volt-276-review-audio-interface-home-studio-170050385.html); [Sound On Sound Volt 876](https://www.soundonsound.com/reviews/universal-audio-volt-876)

### Inferences
- Для VoiceChain «эфирность» складывается из четырёх слоёв: (1) многоступенчатая динамика с заморозкой в паузах (как Compellor: медленный leveler + компрессор с адаптивным релизом + потолок-лимитер); (2) параллельный ВЧ-эксайтер, генерирующий гармоники от транзиентов ВЧ-полосы; (3) параллельный НЧ-«психоакустический бас» в 20–120 Гц без роста пиков; (4) хороший шумодав до всего этого. Пункт (1) особенно важен: «verification gate» решает типичную проблему AGC, когда в паузах поднимается шум.
- Эксайтеры и Big Bottom — лёгкие эффекты, их «дорогой» эффект субъективен. Отзывы хвалят прежде всего шумодав (BEACN) и простоту (RØDE). Конкретных слепых сравнений с данными не найдено.

### Gaps
- Числовые параметры APHEX-блоков в реализации RØDE (частота среза эксайтера, «Harmonics», «Mix», частота Big Bottom) не найдены.
- Независимых слепых тестов «APHEX vs без APHEX» на речи не найдено.

## 5. Где работает DSP, задержка мониторинга, маршрутизация в приложения, процесс настройки

### Takeaway
Почти у всех обработка живёт в железе (микрофон или микшер), а приложение только управляет параметрами и хранит их в устройстве. Отсюда мониторинг уже обработанного голоса с практически нулевой задержкой через свой выход на наушники (BEACN заявляет <5 мс). Маршрутизация в приложения идёт через несколько виртуальных USB-устройств и миксов (Vocaster: Show Mix + Loopback 1/2 + Video Call; Unify: до 4 микрофонов и 6 виртуальных интерфейсов). Исключение — UA Volt: «характер» там аналоговый, а Unison и плагин-мониторинг есть только у Apollo.

### Cited Findings
- BEACN: шумодав выполняется на сигнальном процессоре микрофона и не грузит CPU — [Tom's Hardware](https://www.tomshardware.com/reviews/beacn-mic-and-mix-create); производитель заявляет обработку <5 мс, что позволяет слушать себя в реальном времени — [Sweetwater](https://www.sweetwater.com/store/detail/BeacnMicBk--beacn-mic-usb-c-dynamic-broadcast-microphone-dark) (по поисковой выдержке); RedShark: мониторинг через 3,5 мм на микрофоне «без задержки» — [RedShark News](https://www.redsharknews.com/beacn-mic-review-a-very-solid-performing-microphone). Независимых замеров задержки нет.
- RØDE Unify: точный набор обработки зависит от DSP микрофона, «advanced DSP» есть только у USB-C микрофонов RØDE. До 4 микрофонов, 6 виртуальных аудиоинтерфейсов, мультитрековая запись. На запуске только Windows — [RØDE Unify](https://rode.com/en-us/apps/unify); [AudioTechnology review](https://www.audiotechnology.com/reviews/rode-x-xdm-100-xcm-50-unify); [Tom's Hardware XCM-50](https://www.tomshardware.com/reviews/rode-x-xcm-50-review-solidly-streamer-ready)
- RØDE NT-USB+: через RØDE Central обработка включается в самом микрофоне и работает с любым ПО; RØDE Connect записывает настройки в микрофон — [RØDE: NT-USB+](https://rode.com/en-us/about/news-info/introducing-the-nt-usbplus-professional-usb-microphone) (по поисковой выдержке)
- Vocaster: микшер Show Mix (наушники/колонки и запись), каналы Host/Guest/Aux/Bluetooth/Loopback 1 (из Software Playback 1–2)/Loopback 2 (Playback 3–4), отдельные каналы Video Call L/R. Слайдеры микса не влияют на поканальную запись. Частота всегда 48 кГц. Hub предупреждает о петле обратной связи с колонками — [Vocaster Hub User Guide v1.3](https://fael-downloads-prod.focusrite.com/customer/prod/downloads/vocaster_hub_user_guide_v1.3_en.pdf)
- Elgato Wave MK.2: DSP и микширование в устройстве (32-bit float), Clipguard первым в цепочке Wave FX, gain только через Wave Link 3.0 — [Elgato: Clipguard 2.0](https://www.elgato.com/ww/en/explorer/products/wave/what-is-clipguard-2-0/)
- Shure MOTIV Mix: десктопное приложение для записи, микширования и стрима (Windows 10+, macOS 12+). Monitor Mix даёт смесь входа и воспроизведения для контроля в реальном времени. Микрофоны: MV7i, MV7+, MV6, MV7, MV88+ — [Shure MOTIV Mix guide](https://www.shure.com/en-US/insights/beginners-guide-to-audio-mixing-with-motiv-mix); [Shure MV7+](https://shure.com/en-US/products/microphones/mv7). MV7i: мониторинг микрофона и входа в реальном времени через 3,5 мм, по Mixdown «без задержки» — [Mixdown MV7i review](https://mixdownmag.com.au/reviews/review-shure-mv7i-smart-microphone-and-interface/); MV7: выход на наушники с нулевой задержкой — [PopSci](https://www.popsci.com/reviews/shure-mv7-review/)
- UA Volt: direct monitoring включает Tone, Max, Vintage и 76 Comp (аналог, без задержки); при программном мониторинге direct нужно глушить, иначе звук удвоится. Первое поколение Volt не распознаётся в UAD Console — [UAD Console for Volt Manual](https://help.uaudio.com/hc/en-us/articles/41288447947284). Volt не исполняет UAD-2, поэтому нет Unison-моделей и плагин-мониторинга с низкой задержкой в Console, которые есть у Apollo — [Sound On Sound Volt 876](https://www.soundonsound.com/reviews/universal-audio-volt-876)
- GoXLR официально поддерживает только Windows (7/8/10/11), без macOS и Linux — [поисковая сводка по ритейл-листингам](https://www.adorama.com/tcgoxl.html) (вторичный источник)

### Inferences
- Главное отличие аппаратных решений от программного VoiceChain: обработанный голос слышен в наушниках с задержкой порядка миллисекунд, потому что DSP стоит до DAC наушников внутри одного устройства. Программной цепочке нужен либо очень маленький буфер (WASAPI exclusive/ASIO), либо честный режим «direct monitor сухого сигнала + обработка только в отправку». Этот компромисс надо показывать пользователю явно.
- Стандарт маршрутизации, к которому привыкли пользователи: несколько именованных виртуальных выходов (Stream/Chat/Record) с отдельными миксами плюс loopback для звука приложений. Vocaster (Show Mix + Video Call + Loopback) и Unify (6 виртуальных интерфейсов) — ориентиры.
- Процесс настройки у лидеров короткий: (1) Setup Assistant назначает микрофон на канал и включает обработку по умолчанию (RØDE Connect); (2) Auto Gain 10 с (Focusrite) или постоянный Auto Level (Shure); (3) выбор пресета характера; (4) по желанию подробный режим.
- Аппаратные настройки «едут» вместе с устройством (Vocaster, NT-USB+). Программному продукту стоит компенсировать это профилями, привязанными к ID устройства.

### Gaps
- Измеренные цифры задержки мониторинга с обработкой (RØDE, GoXLR, Vocaster, Elgato) не найдены, есть только заявления «без задержки».
- Список виртуальных устройств Wave Link 3.0 и BEACN App (имена каналов и миксов) не собран. Набор каналов GoXLR (System/Game/Chat/Music/Sample, Broadcast Stream Mix) знаю из памяти, найденным источником не подтверждён.
- Где именно идёт обработка NT-USB Mini в RØDE Connect (в микрофоне или в ПК) — сформулировано неоднозначно, не проверено.
- Apollo Unison подробно (импеданс, gain staging, задержка Console) и Antelope не исследованы.
