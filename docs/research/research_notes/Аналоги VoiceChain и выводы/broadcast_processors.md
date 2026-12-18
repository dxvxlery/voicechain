# Вещательные микрофонные и голосовые процессоры: каноническая цепочка «радийного голоса» и выводы для real-time софтверной цепочки

Дата исследования: 2026-12-16. Первоисточниками служат руководства производителей. Тексты PDF извлечены через `pdftotext`, номера строк в заметки не переносились. Даты документов: Orban OPTIMOD-PC 1101, руководство к ПО v3.4 (по индексу поисковика, октябрь 2017); Omnia VOCO 8, руководство к ПО v1.15 (продукт снят с производства, «LEGACY»); APHEX 230, руководство «Released 05/30/2004»; dbx 286s, руководство без даты; страница Wheatstone/Audioarts Voice 1 и статья Wheatstone «Mic processing, we've heard it all» (опубликована 2025-09-08); Radio World, «Side by Side: Mic Processors» (2012-01-31); JAES, Välimäki et al. (июнь 2022).

Пометки: **[факт]** взято из документа, **[вывод]** — моя интерпретация. Если таблица PDF развалилась при извлечении и соответствие «параметр ↔ диапазон» восстановлено по порядку колонок, это отмечено словами «выравнивание восстановлено».

Ключевые источники:
- Orban OPTIMOD-PC 1101 Operating Manual, SW 3.4 — https://bgs.cc/content/ORB-PC1101E%20MANUAL.pdf
- Omnia VOCO 8 User Manual, SW 1.15 (копия у дистрибьютора) — https://www.decibel.ch/upfiles/documents/omnia-voco-8-manual-w16215015-81457.pdf (официальная ссылка https://telosalliance.com/uploads/Omnia%20Products/Omnia%20Voco%208/Omnia_VOCO%208_Microphone_Processor_Manual_C19315015.pdf отдавала 404)
- APHEX 230 Instruction Manual (2004) — https://www.barryrudolph.com/recall/manuals/aphex230manual.pdf
- dbx 286s User Manual — https://files.hdtvsupply.com/dbx-dbx286sv-um.pdf
- Audioarts (Wheatstone) Voice 1, страница продукта со спецификацией — https://wheatstone.com/voice-1
- Wheatstone, «Mic processing, we've heard it all» (2025-09-08) — https://wheatstone.com/wheat-news/mic-processing/
- Välimäki, Fierro, Schlecht, Backman, «Audio Peak Reduction Using Ultra-Short Chirps», JAES 70(6), 2022 — https://acris.aalto.fi/ws/portalfiles/portal/86964673/Audio_Peak_Reduction_Using_Ultra_Short_Chirps.pdf
- Radio World, «Side by Side: Mic Processors» (2012) — https://www.radioworld.com/industry/side-by-side-mic-processors

---

## Канонический порядок блоков в вещательной голосовой цепочке и почему он такой

### Вывод
Все изученные устройства строят цепочку одинаково. Сначала идёт кондиционирование входа (HPF и фазовый ротатор), затем гейт или экспандер и де-эссер. После них стоит медленная регулировка уровня (AGC или leveler), под ней быстрая компрессия (одно- или многополосная), между ними или вокруг них эквалайзер, а в конце обязательный пиковый лимитер или клиппер, который нельзя выключить. Различаются только места де-эссера и эквалайзера: их ставят и до, и после компрессора.

### Найденное в источниках
**Orban OPTIMOD-PC 1101** (вещательный процессор с режимами для речи). Источник: https://bgs.cc/content/ORB-PC1101E%20MANUAL.pdf
- [факт] Блок кондиционирования входа включает перестраиваемый HPF 18 дБ/окт и отключаемый фазовый ротатор, «located after the stereo enhancer».
- [факт] Дальше идёт двухполосный AGC с окном (window gating): мастер-полоса выше ~200 Гц и басовая ниже ~200 Гц. Затем эквалайзер (басовая полка 6/12/18 дБ/окт и 3 параметрические полосы), затем двух- или пятиполосный компрессор, затем контроллер громкости (CBS / BS.1770) и в конце low-IM look-ahead лимитер. Индикатор AGC в руководстве описан так: «the gain reduction of the slow AGC processing that precedes the multiband compressor».
- [факт] Шкалы индикаторов: AGC до 24 дБ GR («drive the AGC into full 25 dB of gain reduction»), мультибенд до 25 дБ, look-ahead лимитер до 12 дБ.
- [факт] Каналы L/R лимитера не связаны, потому что «the fast release time of this circuit would otherwise cause elements in one channel to modulate the opposite channel objectionably».

**Omnia VOCO 8** (8-канальный микрофонный процессор на карте Omnia.S4, 192 кГц). Источник: https://www.decibel.ch/upfiles/documents/omnia-voco-8-manual-w16215015-81457.pdf
- [факт] В пресете хранятся инверсия полярности, фазовый ротатор, HPF/LPF и частоты раздела полос. Цепочка обработки по руководству: «De-Esser, 3-Band Noise Gate, Pre-EQ, 3-Band Processing, Post-EQ EQ, and a final Brick Wall Limiter».
- [факт] Финальный лимитер — единственный блок, который нельзя полностью отключить: «the output from a processing channel should never exceed 0 dBFS».

**APHEX 230 Master Voice Channel** (2004). Источник: https://www.barryrudolph.com/recall/manuals/aphex230manual.pdf
- [факт] Порядок: микрофонный предусилитель → Lo-Cut (срез ниже 70 Гц, 12 дБ/окт) → фазовый ротатор → динамика (компрессор Easyrider, Logic Assisted Gate, split-band де-эссер) → эквалайзерный блок в порядке Big Bottom → параметрическая полоса → Aural Exciter → выходной уровень.
- [факт] Цитата: «Once the voice signal passes through the dynamics processing, i.e., the compressor, gate and de-esser, it encounters the three equalizer elements.» Пики на выходе рекомендуется держать не выше −6 dBFS.

**dbx 286s**. Источник: https://files.hdtvsupply.com/dbx-dbx286sv-um.pdf
- [факт] Устройство состоит из предусилителя с INSERT и секции обработки, где перечислены Compression, De-essing, Enhancement, Expansion/Gating. Внешние приборы (например, эквалайзер) подключаются в INSERT между предусилителем и обработкой.
- [вывод] Блок-схему я не видел. Порядок «компрессор → де-эссер → энхансер → экспандер» взят из порядка перечисления в руководстве.

**Symetrix 528E**. Спецификация https://www.fullcompass.com/common/files/2350-528EDataSheet.pdf, известна только по сниппету поисковика, PDF не скачался.
- [факт, по сниппету] Порядок: предусилитель mic/line → де-эссер → компрессор/лимитер/downward expander → эквалайзер → выход.

**Wheatstone/Audioarts Voice 1 и M4IP-USB**. Источник: https://wheatstone.com/voice-1
- [факт] Блоки: HPF/LPF, downward expander, де-эссер, широкополосный компрессор с подлежащим медленным AGC, 4-полосный эквалайзер и выходной защитный лимитер.
- [факт] «The equalizer is switchable to be either before or after the compressor, as each style of operation has its own benefits.»

**Сводка Radio World (2012).** Источник: https://www.radioworld.com/industry/side-by-side-mic-processors
- [факт] Фазовый ротатор или «voice symmetry» есть у Vorsis M1, Aphex Channel и Airtools 2x, нет у Presonus Eureka.
- [факт] Во всех четырёх приборах компрессор однополосный. Экспандер или гейт есть у трёх из четырёх.

### Выводы
- [вывод] Порядок обусловлен такими соображениями.
  - HPF стоит первым, иначе рокот, «пыхи» и эффект близости раскачивают детекторы всей цепочки.
  - Ротатор стоит до любой динамики: он меняет пиковый фактор, и компрессор или лимитер после него «видят» более симметричный сигнал.
  - Гейт или экспандер стоит до AGC и компрессора, а их собственное усиление замораживается отдельным гейтом. Иначе компрессор поднимает шум комнаты в паузах.
  - Медленный AGC стоит до быстрого компрессора, чтобы компрессор работал вокруг стабильной рабочей точки.
  - Лимитер или клиппер стоит последним и не отключается: это гарантия потолка, а не окраска звука.
- [вывод] Де-эссер бывает в двух местах:
  - до компрессора (VOCO 8, Symetrix 528E), чтобы сибилянты не вызывали лишнюю компрессию всей полосы;
  - после компрессора (dbx 286s по порядку перечисления), где он работает на уже выровненном уровне.
  dbx обходит зависимость от уровня иначе: порог считается относительно среднего уровня программы (см. раздел про де-эссер).

### Пробелы
- Порядок блоков внутри Omnia.9 и Omnia VOCO (не VOCO 8) и внутри голосового пути Wheatstone M-1/M4IP по оригинальным руководствам не проверен. PDF на wheatstone.com отдают 403 или HTML-заглушку.
- Руководство Symetrix 528E с блок-схемой скачать не удалось.

---

## Что делает фазовый ротатор и стоит ли добавлять его в софтверную цепочку

### Вывод
Фазовый ротатор — каскад all-pass фильтров с плоской АЧХ, обычно «четыре полюса на 200 Гц». Он смещает фазу гармоник относительно основного тона, и асимметричная по природе форма волны голоса становится симметричнее. Пиковый фактор падает на 3–4 дБ (по оценке Orban в другом документе — до 6 дБ), значит, при той же громкости лимитер или клиппер работают меньше. Стоимость в DSP копеечная (около 32 операций на сэмпл), задержка группы около 1,6 мс на НЧ. В софтверную цепочку перед компрессором и лимитером его добавлять стоит. Нужен переключатель, и оценивать результат надо по записи, а не в мониторинге в наушниках.

### Найденное в источниках
**Механизм и параметры**
- [факт] Orban 1101: «The phase rotator makes speech more symmetrical, reducing its peak-to-average ratio by as much as 6 dB without adding nonlinear distortion. Hence, phase rotation can be very useful for loudness processing of speech.» — https://bgs.cc/content/ORB-PC1101E%20MANUAL.pdf
- [факт] Orban 1101: all-pass кроссовер AGC и двухполосника «also helps make speech waveforms more symmetrical». Фазолинейный кроссовер добавляет 4 мс задержки. — там же
- [факт] Первоисточник описания: R. Orban, F. Foti, «What Happens to My Recording When It's Played on the Radio?», AES 111th Convention, ноябрь 2001, paper 5469. Цитата по JAES 2022: ротатор — «typically four poles, all at 200 Hz». Пиковое снижение на речи 3–4 дБ, «simultaneously the audio waveform becomes more symmetric». — https://acris.aalto.fi/ws/portalfiles/portal/86964673/Audio_Peak_Reduction_Using_Ultra_Short_Chirps.pdf
- **[расхождение]** Orban 1101 пишет «до 6 дБ», а статья AES 2001 в пересказе JAES даёт 3–4 дБ на речи. Вероятно, 6 дБ — максимум на отдельных фрагментах, а 3–4 дБ — типичная величина.
- [факт] JAES 2022 трактует «four poles» как 4 каскадных all-pass фильтра 2-го порядка: H(z) = A(z)^4, полюс на fc = 200 Гц. Радиус полюса Orban не раскрывал, авторы подобрали r = 0,8. — там же
- [факт] Импульсная характеристика ротатора — нисходящий ультракороткий чирп с групповой задержкой ~1,6 мс около 0 Гц, убывающей к ВЧ. При r < ~0,98 чирп на слух явно не проявляется, при r → 1 «disturbing change in the signal timbre». Ниже r = 0,6 эффект слишком мал. — там же
- [факт] «Расширенный» ротатор с адаптивным подбором fc в диапазоне 40–200 Гц и r в диапазоне 0,6–0,98 по кадрам испытали на 105 транзиентах (речь, ударные, щелчки). Снижение пика не меньше 1 дБ получено в 43% случаев, не меньше 3 дБ — более чем в 10%. Цена — 32 операции на сэмпл: 4 умножения и 4 сложения на каждый из 4 all-pass. — там же
- [факт] Omnia 6fm (по сниппету руководства): ротатор из «three cascaded second order 200 Hz allpass filter sections». Его рекомендуется выключать, «if previous phase rotation has been performed in your system (in a mic processor for example)». — https://audio.manualsonline.com/manuals/mfg/omnia_industries/6fm.html?p=42 (страница не загружалась, данные только из выдачи поиска)
- [факт] Omnia VOCO 8: ротатор «Increases symmetry on asymmetrical waveforms (such as voice). This in effect reduces the amount of peak energy in the waveform and can make it easier for downstream processing to deal with, resulting in increased loudness and clarity.» Включается отдельно в настройках пресета. — https://www.decibel.ch/upfiles/documents/omnia-voco-8-manual-w16215015-81457.pdf
- [факт] APHEX 230: ротатор построен на all-pass фильтре 4-го порядка и «displacing the time relationship of even harmonics to their fundamentals», поэтому голос «can ride louder through compressors and limiters». Aphex утверждает, что есть и психоакустический эффект «ясности», хотя АЧХ не меняется: «It is all in the ear». — https://www.barryrudolph.com/recall/manuals/aphex230manual.pdf
- [факт] APHEX 230 предупреждает: в наушниках ротатор меняет самовосприятие сильнее, чем сам голос, потому что звук через кость смешивается со звуком из наушников и даёт частичное подавление на некоторых частотах. Оценивать эффект советуют по записи с ротатором и без него. — там же
- [факт] Причина асимметрии — фазовые соотношения основного тона и гармоник, а не DC-смещение. Асимметрия ограничивает усиление, потому что одна полуволна упирается в потолок раньше другой. — https://www.soundonsound.com/sound-advice/q-why-do-waveforms-sometimes-look-lop-sided (по сниппету)
- [факт] iZotope RX Phase: поворот фазы меняет пиковые значения, но не громкость. Адаптивный режим рекомендуют для вокала, на музыке он иногда даёт артефакты высоты тона. — https://s3.amazonaws.com/izotopedownloads/docs/rx9/en/phase/index.html (по сниппету)

### Выводы
- [вывод] Для стримерской цепочки ротатор подходит почти идеально: он линейный (нелинейных искажений нет), почти бесплатный по CPU и практически без задержки (около 1,6 мс групповой на НЧ, латентность буфера не добавляет). Он даёт 1–4 дБ запаса, которые иначе съел бы лимитер или клиппер.
- [вывод] Ставить его после HPF и до первого детектора динамики. Если пользователь дальше пускает сигнал через OBS-лимитер или кодек, ротатор всё равно полезен.
- [вывод] Фиксированный вариант: 4 × all-pass 2-го порядка, fc = 200 Гц, r ≈ 0,8. Адаптивный вариант (перебор fc/r по кадрам) даёт больше, но переключение параметров на лету надо плавно интерполировать, чтобы не было щелчков. Это уже моё предположение, в статье этого нет.
- [вывод] В интерфейсе стоит предупредить, что в мониторинге «звучит иначе». Это нормально и описано в руководстве Aphex. Сравнивать лучше по записи или по A/B на выходе.
- [вывод] Делать ротатор двойным нельзя: если ротатор уже стоит в цепочке, повторный в последующем блоке не нужен (Omnia 6fm советует его отключать).

### Пробелы
- Оригинал статьи AES 2001 (paper 5469) не читался, только цитаты из JAES 2022.
- Данных о том, насколько ротатор снижает потребную работу лимитера именно на потоковых битрейтах (Opus/AAC), не найдено.

---

## Как медленный AGC (leveler) отделён от компрессора и как он «замораживается» в паузах

### Вывод
У Orban AGC — отдельный медленный блок до мультибенда. Скорость восстановления 0,5–20 дБ/с, есть «окно» около 3 дБ, внутри которого скорость падает до «заморозки», и собственный silence gate. Порог этого гейта независим от гейта компрессора, а при срабатывании усиление плавно уходит к заданному «idle gain». У Omnia VOCO 8 отдельного leveler нет: в 3-полосной секции есть «Gate Threshold», ниже которого действие полос «frozen». У Wheatstone медленный AGC «подложен» под компрессор внутри одного блока.

### Найденное в источниках
**Orban 1101: окно (target-zone gating)** — https://bgs.cc/content/ORB-PC1101E%20MANUAL.pdf
- [факт] «If the input program material's level falls within a user-settable window (typically 3dB), then the release time slows to a user-determined level. It can be slow enough (0.5 dB/second) to effectively freeze the operation of the AGC. This prevents the AGC from applying additional, audible gain control to material that is already well controlled.»
- [факт] Окно асимметрично 2:1 вокруг текущего GR: при WINDOW SIZE = 4 дБ оно простирается на 4 дБ в сторону release и на 2 дБ в сторону attack.
- [факт] Для изменений крупнее окна работают обычные attack/release AGC, для меньших — WINDOW RELEASE. Края окна «мягкие»: постоянные времени плавно переходят друг в друга. Нормальное значение WINDOW SIZE — 3 дБ. Окно действует только в мастер-полосе, басовая полоса не окнуется.

**Orban 1101: скорости и отношение**
- [факт] AGC Master Release от 0,5 дБ/с (медленно) до 20 дБ/с (быстро).
- [факт] Отношение AGC — от 2:1 до практически ∞:1. Варианты в таблице: ∞:1, 4:1, 3:1, 2:1. Низкие отношения нужны для «fine arts».
- [факт] Диапазон AGC Gate Threshold — «Off, −44 … −15 dB» (выравнивание таблицы восстановлено). Диапазон AGC Drive −10…+25 дБ, AGC Idle Gain −10…+10 дБ относительно Drive (выравнивание восстановлено).

**Orban 1101: гейтинг в тишине**
- [факт] «There are two independent silence gates in each processing channel of the 1101. The first affects the AGC and the second affects the Multiband Compressor. Each has its own threshold control.»
- [факт] «When gating occurs, the AGC and compressor's recovery times slow drastically to prevent noise rush-up during low-level passages.»
- [факт] AGC Gate «determines the lowest input level that will be recognized as program … lower levels are considered to be noise or background sounds and cause the AGC or multiband compressor to gate, effectively freezing gain to prevent noise breathing». Если порог слишком низкий, процессор «will pump up quiet sounds such as ambience … to unnaturally high levels».
- [факт] Idle gain: «the target gain of the AGC when the silence gate is active. Whenever the silence gate turns on, the gain of the AGC slowly moves towards the idle gain». По умолчанию idle gain равен −Drive (Drive 10 дБ даёт idle GR 10 дБ). Подстройка ±, если в паузах «gain … increase or decrease unnaturally».
- [факт] Гейт мультибенда при срабатывании делает следующее: GR полос 2 и 3 быстро сводится к их среднему, чтобы не было окраски середины; две верхние полосы замораживаются, причём самая верхняя приравнивается к соседней; нижняя полоса ставится по DJ BASS. Так сохраняется средний «наклон» автоэквализации.

**Orban 1101: разделение по полосам**
- [факт] Басовая полоса AGC ограничена BASS COUPLING. По умолчанию 0 дБ: AGC может убирать лишний бас, но не может давать динамический подъём баса.

**Omnia VOCO 8** — https://www.decibel.ch/upfiles/documents/omnia-voco-8-manual-w16215015-81457.pdf
- [факт] В 3-полосной секции: «Gate Threshold — Applies a "gate" to the action of the processing section. Below this threshold, the action of the 3 bands is frozen». В Advanced-режиме это «the action of the band is frozen».
- [факт] Attack и Release заданы в дБ/с. Отношение задаётся в процентах.
- [факт] Отдельно стоит 3-полосный шумовой гейт с параметрами Threshold, Target (floor), Hold и Release в дБ/с. Атака «virtually instantaneous and is not adjustable», чтобы не съедать первый слог. Полосы связываются режимами Master/Slave/Alone.
- [вывод] Отдельного блока «Leveler», упомянутого в задаче, в руководстве VOCO 8 нет. Функции leveler и компрессора совмещены в «3-Band Processing» (Drive/Threshold/Attack/Release/Ratio плюс gate-freeze).

**Wheatstone Voice 1 / M4IP-USB**
- [факт] «Underlying the compressor itself is a slow-rate AGC, which allows the section to perform both level correction and more rapid compression effects simultaneously and transparently. The sidechain is subtly filtered to avoid 'bass build-up'.» Детектор «blends between peak- and power-sensing detectors», колено мягкое, релиз «compound program dependent multiple release rates». — https://wheatstone.com/voice-1
- [факт] В статье Wheatstone 2025 то же самое: sidechain фильтруется «to avoid bass build-up, pumping, and other sonic undesirables». — https://wheatstone.com/wheat-news/mic-processing/

**dbx 286s (без AGC, но с программно-зависимыми временами)** — https://files.hdtvsupply.com/dbx-dbx286sv-um.pdf
- [факт] Атака программно-зависимая: больше 1 с для малых приростов уровня и до 10 мс для больших. Релиз примерно 1–75 дБ/с (ручка DENSITY). Отношение больше 4:1 на уровнях на 20 дБ выше порога. Выравнивание таблицы спецификаций восстановлено.
- [факт] Drive на 12 часах «can add up to 20dB of gain to low signal levels». Это прямой источник подъёма шума в паузах.

### Выводы
- [вывод] Схема для софта:
  - Leveler — отдельный детектор (RMS или K-weighted, окно 0,3–1 с) с подвижной целевой точкой, скорость 0,5–3 дБ/с для голоса.
  - «Окно» ±(1,5…3) дБ асимметрично 2:1: внутри окна скорость падает почти до нуля.
  - Отдельный voice-activity/silence gate по порогу относительно минимального уровня («−44…−15 дБ» у Orban — ориентир для относительной шкалы). В паузе усиление не растёт, а медленно уходит к idle gain.
- [вывод] Гейт или freeze должны быть отдельными для leveler и для компрессора с разными порогами. Leveler должен замораживаться раньше, то есть при более высоком пороге, потому что его ошибка «накачивает» шум дольше.
- [вывод] Шумовой гейт или экспандер на выходе — это отдельная задача: заглушить фон. Freeze AGC — другая задача: не поднимать фон. Нужны оба механизма.

### Пробелы
- Конкретные постоянные времени детектора тишины (hold/attack гейта AGC) у Orban в руководстве не приведены.
- Точные числовые диапазоны Gate Threshold, attack и release у VOCO 8 в руководстве не указаны (только единицы).

---

## Почему двухступенчатая динамика (медленный AGC + быстрый компрессор + лимитер), а не один тяжёлый компрессор

### Вывод
Каждая ступень решает свою задачу на своей шкале времени. AGC за секунды убирает разницу уровней между говорящими и дистанцию до микрофона и почти не меняет текстуру. Компрессор за десятки и сотни миллисекунд формирует плотность и «тембр» голоса. Лимитер или клиппер за миллисекунды срезают пики. Один тяжёлый компрессор вынужден быть одновременно быстрым и глубоким, а это и даёт «накачку», «дыхание» шума и «стену звука».

### Найденное в источниках
- [факт] Orban: «Compression reduces dynamic range relatively slowly in a manner similar to riding the gain. Limiting and clipping, on the other hand, reduce the short-term peak-to-average ratio of the audio.» «Limiting increases audio density … can also result in an unattractive busier, flatter, or denser sound.» — https://bgs.cc/content/ORB-PC1101E%20MANUAL.pdf
- [факт] Orban: AGC перед мультибендом «makes audio levels more consistent without significantly altering texture. Then the multiband compression audibly changes the density of the sound and dynamically re-equalizes it». — там же
- [факт] Комбинации по Orban:
  - лёгкий AGC + лёгкая компрессия дают широкую динамику;
  - умеренный AGC + лёгкая компрессия дают «open, natural»;
  - умеренный AGC + умеренная компрессия дают плотнее;
  - умеренный AGC + тяжёлая компрессия с быстрым релизом дают «wall of sound» и усталость слушателя.
  — там же
- [факт] Orban: быстрый AGC release и быстрый мультибенд-релиз создают плотность, которая «sounds different». Их можно «trade off» друг против друга. — там же
- [факт] Orban: «The effectiveness with which this can be accomplished without introducing objectionable side effects (such as pumping or intermodulation distortion) is the single best measure of audio processing effectiveness.» «The best sounding limiting is no limiting at all.» — там же
- [факт] Wheatstone: медленный AGC под компрессором позволяет «both level correction and more rapid compression effects simultaneously». На выходе стоит защитный лимитер: «If you do end up with a screamer in the studio, you have another 12 dB of headroom for final peak limiting». Входной запас — 32 дБ. — https://wheatstone.com/wheat-news/mic-processing/
- [факт] VOCO 8: финальный brick-wall лимитер с регулировкой drive и release (по умолчанию «Medium Fast»). Громкие пресеты «lean heavily on the final brick wall limiter»: у M&F Natural Loud +6 дБ drive и «Fast» release, у умеренных +1,4…1,6 дБ. — https://www.decibel.ch/upfiles/documents/omnia-voco-8-manual-w16215015-81457.pdf
- [факт] APHEX 230: компрессор Easyrider «automatically adapts to voice waves in a manner that greatly reduces any pumping effect». У него одна ручка RELEASE: «For thick and loud, go faster. For more natural and "open", go slower.» Глубину задаёт Gain предусилителя. В эфирной студии можно «max out the gain reduction to allow for wandering jocks», но тогда в паузах растёт фон. Гейт помогает «but don't expect too much». — https://www.barryrudolph.com/recall/manuals/aphex230manual.pdf
- [факт] Orban, look-ahead: «examining a few milliseconds of the unprocessed sound before it is limited». Лимитер работает на 192 кГц, поэтому овершут после SRC или ЦАП не превышает 0,5 дБ. — https://bgs.cc/content/ORB-PC1101E%20MANUAL.pdf
- [факт] Orban, запас для кодеков: «allowing 3dB headroom should prevent audible overshoot-induced clipping in low bite-rate systems (e.g., 32 kbps streams), while 2dB is adequate for 128kbps and above». — там же
- [факт] Orban, задержка. Полная цепочка с look-ahead лимитером: 23,7 мс (all-pass кроссовер AGC) или 28 мс (линейный). Без лимитера около 3–4 мс. До ~25 мс «can cause bone conduction comb filtering of the DJ/presenters' voices … almost always very uncomfortable». Для мониторинга в наушники есть отдельный выход «PROCESSOR WITHOUT LIMITING». — там же
- [факт] Wheatstone обрабатывает на 96 кГц по трём причинам: вдвое меньше задержка конверсии (их цитата: «even short delays can produce comb-filter coloration» при костной проводимости), точнее ВЧ-эквалайзер вдали от нулей на Fs/2, точнее пиковые детекторы. — https://wheatstone.com/voice-1
- [факт] dbx 286s: релиз программно-зависимый, «to minimize audible compression-induced side effects». — https://files.hdtvsupply.com/dbx-dbx286sv-um.pdf

### Выводы
- [вывод] Против «накачки» и «дыхания» в железе используется одинаковый набор приёмов:
  1. медленный AGC с окном, который не реагирует на мелкие колебания;
  2. freeze в паузах;
  3. программно-зависимые и составные релизы (быстрый для коротких пиков, медленный для «тела»);
  4. ВЧ-фильтрация sidechain, чтобы бас не «качал» всю полосу;
  5. ротатор, который уменьшает пики и снижает потребную работу лимитера;
  6. мультибенд, в котором громкий бас не давит середину.
- [вывод] Для стримера бюджет латентности жёсткий. Look-ahead должен быть единицами миллисекунд (1–5 мс), а не 20+ мс, как у вещательных лимитеров. Если пользователь слышит себя в наушниках через цепочку, ему нужен низколатентный тракт мониторинга: Orban прямо разводит выходы «с лимитером» и «без лимитера» по этой причине.
- [вывод] Потолок выхода для стримов: −1…−3 dBTP с true-peak (oversampled) детектором. Это следует из рекомендации Orban о 2–3 дБ запаса под кодек и о 0,5 дБ на межсэмпловые пики.

### Пробелы
- Типичные значения ratio, attack и release компрессора у Omnia/Orban для речи в абсолютных единицах (мс) в найденных руководствах не приведены: VOCO задаёт их в дБ/с, Orban в относительных шкалах.
- Linear Acoustic AERO: по документации найдена только общая информация. AEROMAX — «multistage loudness and dynamic range control» с BS.1770-3. CrowdControl защищает диалог. На 5.1 управление громкостью обходится, остаётся только защитный лимитер. Речевая специфика AGC не описана. — https://telosalliance.com/Linear/AERO8000 (по сниппету)

---

## Типичные мультибенд-настройки для голоса и место де-эссера

### Вывод
Вещательный голос обрабатывают в 2–3 полосах, не в 5. Пятиполосный режим Orban рассчитан на программу в целом. Типичные разделы: нижний 80–250 Гц (чаще 80–90 Гц), верхний 1,3–2,6 кГц (чаще ~2,1 кГц). Сибилянты лежат в 4–10 кГц с центром около 6–8 кГц. Де-эссер в современных устройствах сплит-полосный или узкополосный (режет только найденную полосу), а не широкополосный. Ставят его до компрессора, либо делают его порог относительным к среднему уровню, чтобы работа не зависела от громкости.

### Найденное в источниках
**Мультибенд**
- [факт] Частоты раздела в заводских пресетах VOCO 8 (3 полосы):

  | Пресет | Нижний раздел | Верхний раздел |
  |---|---|---|
  | M&F Soft tone | 80 Гц | 1,38 кГц |
  | M&F News Presenter | 90 Гц | (не указан) |
  | M&F Natural Loud | 250 Гц | 2,6 кГц |
  | M&F Natural | 250 Гц | 2,11 кГц |
  | M Punchy | 90 Гц | 2,26 кГц |
  | M Hot tone | 90 Гц | 2,11 кГц |
  | M Hit tone | 80 Гц | 1,3 кГц |
  | M Big Voice | 90 Гц | 2,11 кГц |
  | F Structured / F Hit tone | 80 Гц | 1,3 кГц |
  | F High Mid | 200 Гц | 1,3 кГц |

  — https://www.decibel.ch/upfiles/documents/omnia-voco-8-manual-w16215015-81457.pdf
- [факт] Приёмы в пресетах VOCO 8:
  - на мужской «Punchy» пороги в средней и верхней полосах ниже, в нижней высокий порог (меньше работы), атака медленнее, релиз намного быстрее;
  - у «Hot tone» drive +8 дБ на все полосы, выход «ковшом» (подъём краёв, провал середины);
  - на женских ratio мягче, атака быстрая, релиз медленнее (самый медленный на средней и верхней полосах), на выходе подрез середины −2 дБ и подъём низа +3,4 дБ;
  - «F High Mid» поднимает верхнюю полосу на +5,2 дБ и компенсирует это −1,4 дБ drive лимитера, чтобы «keep things from getting too harsh»;
  - «News Presenter» без добавочного drive, с более медленными релизами.
  — там же
- [факт] В VOCO 8 есть функция «Fidelity», которая сохраняет спектральный баланс оригинала при тяжёлой обработке, пропорционально двигая пороги полос. — там же
- [факт] Двухполосный AGC Orban делит на ~200 Гц: мастер-полоса выше, басовая ниже. Двухполосная структура «preserves the frequency balance between midrange and high frequency elements». — https://bgs.cc/content/ORB-PC1101E%20MANUAL.pdf
- [факт] Wheatstone Voice 1, сводка Radio World по M1, APHEX 230 и dbx 286s: компрессор однополосный (широкополосный). Мультибенд в голосовой цепочке не обязателен. — https://www.radioworld.com/industry/side-by-side-mic-processors ; https://wheatstone.com/voice-1

**Де-эссер**
- [факт] dbx 286s: энергия сибилянтов «sharp rise above 1kHz and most of the energy in the 4kHz to 10kHz band, centered on 6kHz to 8kHz». Для голоса ставят 4–8 кГц, диапазон HPF детектора 800 Гц–10 кГц, 12 дБ/окт. Детектор сравнивает ВЧ-энергию с полной. Порог задан «as a percentage of the average program level … so the amount of de-essing remains constant with changes in input level». Ослабление широкополосное, релиз программно-зависимый, ~1 мс/дБ. — https://files.hdtvsupply.com/dbx-dbx286sv-um.pdf
- [факт] APHEX 230: сибилянты «centers around either 6kHz or 10kHz depending on the voice». Обычные де-эссеры «duck the whole voice signal», а 230 split-band на кроссоверах Linkwitz-Riley режет только сибилянты и работает «like an automatic downward shelving equalizer». Атака и релиз фиксированы под голос, де-эссер не совмещён с лимитером. — https://www.barryrudolph.com/recall/manuals/aphex230manual.pdf
- [факт] Wheatstone Voice 1: «Recursive-style true (not broadband) De-Esser», порог −10…−60 dBFS (по умолчанию −20), релиз 50–500 мс (по умолчанию 100 мс), частота 20 Гц–20 кГц (по умолчанию 4 кГц). Де-эссер «attenuates only the frequency range sensed … This makes its action much less obvious». — https://wheatstone.com/voice-1
- [факт] Omnia VOCO 8: частота сибилянтов определяется «instantaneously on the fly and does not require manual adjustment». Пользователь задаёт максимальное ослабление и Q вырезки вокруг найденной частоты. Де-эссер стоит первым блоком цепочки. Во всех заводских пресетах де-эссер выключен. — https://www.decibel.ch/upfiles/documents/omnia-voco-8-manual-w16215015-81457.pdf
- [факт] Orban 1101: для «Transient loudness events (like esses in speech)» в контроллере громкости есть Speech-Mode пороги компрессора полос B4/B5. Это мультибенд-способ подавлять сибилянты. — https://bgs.cc/content/ORB-PC1101E%20MANUAL.pdf

**Экспандер и гейт (параметры)**
- [факт] Wheatstone Voice 1, downward expander: порог −60…0 dBFS (по умолчанию −40), close 50 мс–3 с (по умолчанию 300 мс), глубина 0–40 дБ (по умолчанию 14 дБ). Компрессор: порог −10…−50 dBFS (по умолчанию −40), атака 0,2 мс–1 с (по умолчанию 1 мс), релиз 33 мс–1 с (по умолчанию 150 мс), мягкое колено до 20:1. — https://wheatstone.com/voice-1
- [факт] APHEX 230 Logic Assisted Gate: срабатывание запускает полный цикл attack-hold-release, тайминги «pre-optimized for voice». Глубину советуют ставить максимальной для полной тишины и минимальной при нескольких открытых микрофонах. — https://www.barryrudolph.com/recall/manuals/aphex230manual.pdf
- [факт] dbx 286s: экспандер до 10:1. Низкие отношения с высоким порогом подходят для мягкого downward expansion на голосе, высокие — для гейтинга. — https://files.hdtvsupply.com/dbx-dbx286sv-um.pdf
- [факт] Отзыв на Vorsis M1 (май 2010, автор — региональный представитель дистрибьютора SCMS, возможен конфликт интересов): экспандер даёт «really clean "gate" once I quit talking» без рубленности. — https://www.thebdr.net/the-vorsis-m1-microphone-processor/

**Эквалайзер (типичные точки)**
- [факт] Wheatstone Voice 1. Полосы: LF-полка 20–200 Гц, 2 параметрических по 0,2–3 окт, HF-полка 2–20 кГц, ±14 дБ. Значения при включении: LOW 50 Гц +6; MID1 800 Гц, 0,5 окт, −4; MID2 2,8 кГц, 0,66 окт, +3; HIGH 16 кГц +8. — https://wheatstone.com/voice-1
- [факт] VOCO 8: Pre-EQ и Post-EQ по 4 полосы (FAT/LOW/MID/HIGH). LOW «for cutting some of the typical low midrange "mud" due to proximity effect». — https://www.decibel.ch/upfiles/documents/omnia-voco-8-manual-w16215015-81457.pdf
- [факт] APHEX 230: параметрику «best used to dip out annoying sounds rather than trying to peak up what's lacking». Для подъёма используются энхансеры Big Bottom и Aural Exciter. — https://www.barryrudolph.com/recall/manuals/aphex230manual.pdf

### Выводы
- [вывод] Для софта: 3 полосы с разделами ~120–250 Гц и ~2–2,5 кГц на Linkwitz-Riley или all-pass кроссоверах. All-pass кроссоверы у Orban дополнительно «симметризуют» речь. Мультибенд — опциональный режим «плотный/громкий» поверх обязательного широкополосного компрессора с медленным AGC.
- [вывод] Де-эссер стоит делать сплит-полосным с порогом относительно полной энергии (как у dbx) или со слежением за частотой (как у VOCO). Ставить его до компрессора, чтобы сибилянты не вызывали широкополосный GR. Если он стоит после компрессора, порог должен быть относительным.

### Пробелы
- Конкретные ratio по полосам у VOCO 8 задаются в процентах, числовых значений в руководстве нет.
- Частоты раздела пятиполосника Orban 1101 и аналогичные данные для Omnia.9 и Wheatstone M4IP в рамках поиска не извлекались.
- TC Electronic M3000/Finalizer для голоса: источников не искал, данных нет.

---

## Как организованы пресеты и какие принципы перенести в real-time софтверную цепочку для стримеров и подкастеров

### Вывод
Вещательные пресеты организованы по голосу (M/F/M&F), по степени обработки (Open/Natural/Soft → Punchy/Hot/Big Voice/Loud), по микрофону (RE20, SM7) и по жанру (News-Talk, Sports). Различаются они в основном частотами раздела полос, drive и порогами по полосам, скоростью релиза, выходным «ковшом» и драйвом финального лимитера. Порядок блоков в пресетах не меняется.

### Найденное в источниках
- [факт] VOCO 8: пресеты «designed for male voices (presets beginning with the letter M), female voices (… F), or both (… M&F), each with varying degrees of processing». С версии 1.14 добавлены пресеты под RE-20 и SM7. Финальный эквалайзер во всех пресетах плоский, но частоты и Q его полос подобраны под каждый пресет. — https://www.decibel.ch/upfiles/documents/omnia-voco-8-manual-w16215015-81457.pdf
- [факт] Orban 1101: NEWS-TALK использует быстрый мультибенд-релиз, чтобы «quickly perform automatic equalization of substandard program material, including telephone». SPORTS — «similar to NEWS-TALK except the AGC Release … is slower and the Gate Threshold is higher … so the preset does not pump this up». Речь идёт о шуме трибун. — https://bgs.cc/content/ORB-PC1101E%20MANUAL.pdf
- [факт] Детектор речи и музыки у Orban: речь определяется, если вход моно и «there are syllabic pauses at least once every 1.5 seconds». — там же
- [факт] VOCO 8: функция «Dominate-it» приглушает остальные микрофоны, когда говорит канал с приоритетом. Это ducking. — https://www.decibel.ch/upfiles/documents/omnia-voco-8-manual-w16215015-81457.pdf
- [факт] Wheatstone о реальной эксплуатации: ведущие «constantly goosing the mic processors to get that big voice». Защита от этого — выходной лимитер с 12 дБ запаса и 32 дБ входного запаса. — https://wheatstone.com/wheat-news/mic-processing/
- [факт] APHEX 230: «Always err on the conservative side» для энхансера. Пики не выше −6 dBFS на выходе устройства, которое стоит перед дальнейшим микшированием. — https://www.barryrudolph.com/recall/manuals/aphex230manual.pdf

### Выводы: принципы для VoiceChain
Всё ниже — выводы на основе приведённых фактов.
1. **Фиксированный порядок:** HPF (70–100 Гц, 12–18 дБ/окт) → фазовый ротатор → экспандер или гейт (быстрая атака, hold, мягкий релиз) → де-эссер (сплит-полоса) → Pre-EQ (подрезка грязи и близости) → leveler (медленный AGC) → компрессор (широкополосный, опционально 3-полосный) → Post-EQ или энхансер → true-peak лимитер со своим «drive» на выходе. Пользователь меняет параметры, а не порядок. Исключение — переключатель EQ до/после компрессора, как у Wheatstone.
2. **Leveler с окном и freeze:** скорость 0,5–3 дБ/с, окно около 3 дБ с асимметрией 2:1, внутри окна скорость почти нулевая. Отдельный silence gate с собственным порогом, в паузе усиление уходит к idle gain. Порог гейта задаётся относительно измеренного шумового пола (калибровка в мастере подбора), а не абсолютным числом.
3. **Отдельный freeze для компрессора и мультибенда:** при гейте полосы сводятся к среднему GR, чтобы не менялась окраска (приём Orban).
4. **Компрессор с программно-зависимым релизом** (составной быстрый и медленный, ориентир по Wheatstone: атака около 1 мс, релиз около 150 мс по умолчанию), мягким коленом и ВЧ-фильтрованным sidechain против басовой «накачки». Детектор — смесь пикового и RMS.
5. **Ротатор включён по умолчанию:** 4 × all-pass 2-го порядка, 200 Гц, r около 0,8. В интерфейсе предупреждение, что в мониторинге звучит иначе.
6. **Лимитер в конце, неотключаемый.** Look-ahead 1–5 мс (не 20+ мс вещательных), true-peak детектор с оверсемплингом, потолок −1…−2 dBTP (Orban советует 2–3 дБ запаса под кодеки). Громкость набирается в основном AGC и компрессором, а не лимитером: громкие пресеты VOCO опираются на лимитер, и это уже выбор «Loud».
7. **Латентность — главный компромисс для стримера.** По данным Orban и Wheatstone, задержка порядка 3–25 мс даёт неприятную гребенчатую фильтрацию при самопрослушивании через кость. Нужен режим мониторинга без look-ahead или с меньшим look-ahead, либо общий бюджет ≤ ~5 мс.
8. **Пресеты по осям:** голос (M/F/универсальный) × интенсивность (Natural → Punchy → Loud) × сценарий (подкаст/разговор, игровой стрим с криками и смехом, «спорт» с шумной комнатой и высоким порогом гейта и медленным AGC). Различия пресетов: частоты раздела (низ 80–250 Гц, верх 1,3–2,6 кГц), drive и порог по полосам, скорость релиза, выходной наклон, drive лимитера. Отдельные пресеты под популярные микрофоны (SM7B/RE20) — практика VOCO.
9. **Защита от «крикунов»:** запас по входу и отдельный быстрый лимитер. Для стримера это крики в игре; Wheatstone закладывает 12 дБ запаса под финальный пиковый лимитинг.
10. **Детектор «речь или пауза»** с правилом вроде «слоговая пауза хотя бы раз в 1,5 с» (Orban) может управлять freeze и порогами вместо фиксированного порога.

### Пробелы
- Telos Omnia.9 и VOCO (не 8), Orban «Optimod Mic» или аналог в Optimod-PC v4+, TC M3000/Finalizer: первичные документы не найдены или не изучены. Существование отдельного продукта «Orban Optimod Mic» не подтверждено.
- Wheatstone M-1 и M4IP: PDF руководств недоступны (403 или HTML-заглушка). Использованы страница Voice 1 (тот же алгоритм по словам Wheatstone) и статья 2025 года.
- Независимых измерений или слепых тестов «двухступенчатая динамика против одного компрессора» не найдено. Аргументация основана на описаниях производителей.
