'use strict';
(() => {
const VC = window.VC;
const MONO = '"Geist Mono","JetBrains Mono","Cascadia Mono",Consolas,monospace';
const $ = s => document.querySelector(s);
const $$ = s => [...document.querySelectorAll(s)];
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
const P = o => (o.v = o.def, o);
const esc = s => String(s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const errText = e => (e && e.message) || String(e || 'Неизвестная ошибка');

// Hardware-facing constants come from schema.js, generated from the Rust crates (crates/chainstate schema.rs).
const SCH = window.VC_SCHEMA;
// Stage indices of gainReduction[] — order of the dsp Stage enum, not of processing.
const STAGE = SCH.stages;
const MB_MAX = SCH.mbMaxBands, RES_N = SCH.resBands;
const SAT_LABEL = { tape: 'Лента', tube: 'Лампа', hard: 'Жёсткая' };
const EXC_LABEL = { tube: 'Лампа', tape: 'Лента' };
const MB_DET_LABEL = { peak: 'По пикам', rms: 'По среднему' };
const NR_POS_LABEL = { false: 'В начале', true: 'После сжатия' };
const ONOFF = { false: 'Выкл', true: 'Вкл' };
const DEESS_DET_LABEL = { level: 'По громкости', ratio: 'По доле шипящих' };

// Typical coloration of popular microphones and rooms: the curves ([type, Hz, dB at full strength, Q]) are the DSP's own,
// from schema.js; only the names live here.
const MIC_NAMES = {
  none: ['Без коррекции', 'без коррекции'], sm7b: ['Shure SM7B', 'SM7B'], sm58: ['Shure SM58', 'SM58'],
  at2020: ['Audio-Technica AT2020', 'AT2020'], nt1: ['Rode NT1 / NT1-A', 'NT1'], podmic: ['Rode PodMic', 'PodMic'],
  yeti: ['Blue Yeti', 'Yeti'], quadcast: ['HyperX QuadCast', 'QuadCast'], budget: ['Бюджетный USB (Fifine и т.п.)', 'USB-микрофон'],
  headset: ['Гарнитура', 'гарнитура'], laptop: ['Встроенный в ноутбук', 'ноутбук'],
};
const ROOM_NAMES = {
  neutral: ['Обработанная / нейтральная', 'Нейтральная'], small: ['Маленькая гулкая комната', 'Маленькая'], large: ['Большая комната с эхом', 'Большая'],
};
const named = (curves, names) => Object.fromEntries(curves.map(([id, f]) => { const [name, short] = names[id] || [id, id]; return [id, { name, short, f }]; }));
const MIC_MODELS = named(SCH.micModels, MIC_NAMES);
const MIC_ROOMS = named(SCH.micRooms, ROOM_NAMES);
const labelsOf = (o, k) => Object.fromEntries(Object.entries(o).map(([id, v]) => [id, v[k]]));

// ---------- module model (processing order) ----------
const MODS = [
  { id: 'hpf', name: 'Срез низа', color: '#3b82f6', key: 'freq', desc: 'Убирает гул, удары по столу и «бубнение» ниже голоса.', p: {
    freq: P({ label: 'Частота', unit: 'Гц', log: 1 }),
    slope: P({ label: 'Крутизна', choices: [12, 18, 24], unit: 'дБ/окт' }) } },
  { id: 'mic', name: 'Микрофон и комната', color: '#818cf8', desc: 'Выравнивает типичную окраску микрофона, «бубнение» вблизи и гулкость маленькой комнаты.', p: {
    model: P({ label: 'Микрофон', choices: Object.keys(MIC_MODELS), labels: labelsOf(MIC_MODELS, 'name') }),
    room: P({ label: 'Комната', choices: Object.keys(MIC_ROOMS), labels: labelsOf(MIC_ROOMS, 'short') }),
    strength: P({ label: 'Сила', unit: '%' }),
    proximity: P({ label: 'Близость', unit: '%' }) } },
  { id: 'nr', name: 'Шумодав', color: '#06b6d4', key: 'amt', desc: 'Одна ручка, как у NS1: сам находит гул, шипение и вентилятор и убирает их без задержки.', p: {
    amt: P({ label: 'Сила', unit: '%' }),
    sens: P({ label: 'Чувствительность', unit: '%' }),
    ai: P({ label: 'ИИ-подавление', unit: '%' }),
    post: P({ label: 'Где стоит', choices: [false, true], labels: NR_POS_LABEL }) } },
  { id: 'gate', name: 'Гейт', color: '#22c55e', key: 'thr', desc: 'Глушит фон в паузах: клавиатуру, дыхание, шум комнаты. Стоит после шумодава, поэтому порог можно держать ниже.', p: {
    thr: P({ label: 'Порог', unit: 'дБ' }),
    range: P({ label: 'Глубина', unit: 'дБ' }),
    att: P({ label: 'Атака', unit: 'мс', log: 1 }),
    hold: P({ label: 'Удержание', unit: 'мс' }),
    rel: P({ label: 'Релиз', unit: 'мс', log: 1 }),
    auto: P({ label: 'Порог сам по шуму', choices: [false, true], labels: ONOFF }),
    margin: P({ label: 'Запас над шумом', unit: 'дБ' }) } },
  { id: 'breath', name: 'Дыхание', color: '#14b8a6', key: 'amt', desc: 'Делает тише вдохи и шорохи между словами. Сами слова и их тихие концы не трогает.', p: {
    amt: P({ label: 'Насколько тише', unit: '%', fmt: v => v < 0.5 ? '0 дБ' : '−' + (v * 0.2).toFixed(1) + ' дБ' }),
    sens: P({ label: 'Чувствительность', unit: '%' }) } },
  { id: 'lev', name: 'Автогромкость', color: '#84cc16', key: 'target', desc: 'Плавно подтягивает громкость к цели: отошёл от микрофона или заговорил тише — подровняет. В паузах замирает.', p: {
    target: P({ label: 'Цель', unit: 'дБ' }),
    range: P({ label: 'Запас', unit: 'дБ', fmt: v => '±' + v.toFixed(1) + ' дБ' }),
    speed: P({ label: 'Скорость', unit: '%' }),
    floor: P({ label: 'Порог паузы', unit: 'дБ' }) } },
  { id: 'res', name: 'Антирезонанс', color: '#eab308', desc: 'Находит гулкие и «звенящие» частоты и прижимает их только в те моменты, когда они выпирают.', p: {
    depth: P({ label: 'Глубина', unit: 'дБ', fmt: v => (v < 0.05 ? '0.0' : '−' + v.toFixed(1)) + ' дБ' }),
    sens: P({ label: 'Чувствительность', unit: '%' }),
    speed: P({ label: 'Скорость', unit: '%' }),
    auto: P({ label: 'Частоты сам', choices: [false, true], labels: ONOFF }) } },
  { id: 'deess', name: 'Де-эссер', color: '#a855f7', key: 'range', desc: 'Смягчает резкие «с», «ш», «щ».', p: {
    thr: P({ label: 'Порог', unit: 'дБ' }),
    freq: P({ label: 'Частота', unit: 'Гц', log: 1 }),
    range: P({ label: 'Глубина', unit: 'дБ' }),
    width: P({ label: 'Ширина', unit: 'окт', fmt: v => v.toFixed(1) + ' окт' }),
    att: P({ label: 'Атака', unit: 'мс', log: 1 }),
    rel: P({ label: 'Релиз', unit: 'мс', log: 1 }),
    share: P({ label: 'Доля шипящих', unit: 'дБ' }),
    det: P({ label: 'Слушает', choices: ['level', 'ratio'], labels: DEESS_DET_LABEL }),
    auto: P({ label: 'Частота сама', choices: [false, true], labels: ONOFF }) } },
  { id: 'eq', name: 'Эквалайзер', color: '#e5e5e5', desc: 'Тембр голоса. Тяни точки на графике или крути ручки выбранной полосы.' },
  { id: 'comp', name: 'Компрессор', color: '#f59e0b', key: 'thr', desc: 'Выравнивает громкость: тихие слова громче, громкие тише.', p: {
    thr: P({ label: 'Порог', unit: 'дБ' }),
    ratio: P({ label: 'Степень', unit: ':1', log: 1 }),
    att: P({ label: 'Атака', unit: 'мс', log: 1 }),
    rel: P({ label: 'Релиз', unit: 'мс', log: 1 }),
    knee: P({ label: 'Мягкость', unit: 'дБ' }),
    makeup: P({ label: 'Добавить', unit: 'дБ', signed: 1 }),
    mix: P({ label: 'Микс', unit: '%' }),
    autorel: P({ label: 'Авторелиз', unit: '%' }),
    schpf: P({ label: 'Не слушать низ', unit: 'Гц', fmt: v => v < 20 ? 'выкл' : Math.round(v) + ' Гц' }) } },
  { id: 'mb', name: 'Мультибенд', color: '#ec4899', key: 'count', desc: 'Компрессор по полосам: прижимает гул, «бубнение» или резкие верха только тогда, когда они громче порога.', p: {
    count: P({ label: 'Полос', unit: '' }),
    det: P({ label: 'Слушает', choices: ['peak', 'rms'], labels: MB_DET_LABEL }),
    mix: P({ label: 'Микс', unit: '%' }),
    out: P({ label: 'Выход', unit: 'дБ', signed: 1, bipolar: 1 }),
    link: P({ label: 'Связь полос', unit: '%' }),
    up: P({ label: 'Подтянуть тихое', unit: 'дБ', signed: 1 }),
    upthr: P({ label: 'Порог подтяжки', unit: 'дБ' }),
    upgate: P({ label: 'Шум не тянуть', unit: 'дБ' }) } },
  { id: 'ny', name: 'Параллельная компрессия', color: '#fb7185', key: 'blend', desc: 'Сильно сжатая копия голоса с подъёмом низа и верха подмешивается под чистый голос: плотнее и «дороже», но без расплющивания.', p: {
    drive: P({ label: 'Сила сжатия', unit: '%' }),
    blend: P({ label: 'Подмес', unit: '%' }),
    tone: P({ label: 'Улыбка', unit: '%' }),
    speed: P({ label: 'Скорость', unit: '%' }) } },
  { id: 'exc', name: 'Воздух', color: '#38bdf8', key: 'freq', desc: 'Добавляет «воздух» и блеск: рождает обертона выше выбранной частоты и подмешивает их к голосу.', p: {
    mode: P({ label: 'Характер', choices: ['tube', 'tape'], labels: EXC_LABEL }),
    freq: P({ label: 'Частота', unit: 'Гц', log: 1 }),
    drive: P({ label: 'Драйв', unit: '%' }),
    mix: P({ label: 'Количество', unit: '%' }) } },
  { id: 'sat', name: 'Сатурация', color: '#f97316', key: 'drive', desc: 'Тепло и плотность, как у ленты или лампы.', p: {
    mode: P({ label: 'Характер', choices: ['tape', 'tube', 'hard'], labels: SAT_LABEL }),
    drive: P({ label: 'Драйв', unit: '%' }),
    tone: P({ label: 'Тон', unit: '', bipolar: 1 }),
    mix: P({ label: 'Микс', unit: '%' }) } },
  { id: 'lim', name: 'Лимитер', color: '#ef4444', key: 'ceil', desc: 'Не даёт звуку перегрузиться — страховка на выходе.', p: {
    ceil: P({ label: 'Потолок', unit: 'дБ' }),
    rel: P({ label: 'Релиз', unit: 'мс', log: 1 }),
    look: P({ label: 'Просмотр вперёд', choices: [0, 0.5, 1, 3, 5, 7], unit: 'мс' }),
    hold: P({ label: 'Удержание', unit: 'мс' }),
    tp: P({ label: 'Межсэмпловые пики', choices: [false, true], labels: ONOFF }),
    clip: P({ label: 'Мягкий клип', choices: [false, true], labels: ONOFF }) } },
];
const M = Object.fromEntries(MODS.map(m => [m.id, m]));
const EQC = ['#60a5fa', '#f472b6', '#facc15', '#a78bfa'];
const band = (name, type) => ({ name, type, on: true, p: {
  f: P({ label: 'Частота', unit: 'Гц', log: 1 }),
  g: P({ label: 'Усиление', unit: 'дБ', signed: 1, bipolar: 1 }),
  q: P({ label: 'Ширина Q', log: 1, fmt: v => v.toFixed(2) }) } });
M.eq.bands = [band('Низ', 'ls'), band('Середина', 'pk'), band('Присутствие', 'pk'), band('Воздух', 'hs')];
M.eq.sel = 2; M.eq.hov = -1; M.eq.solo = null;

// Multiband: bands live in `mbb` (not `bands`, which the EQ code owns); `xo` are 5 crossovers, the first count-1 are heard.
const MBC = ['#60a5fa', '#34d399', '#facc15', '#fb923c', '#f472b6', '#a78bfa'];
// Default crossovers for each band count, as the backend resets them (schema.js).
const XO_DEF = (window.VC_SCHEMA || {}).mbCrossovers || {};
const mbBand = () => ({ on: true, p: {
  thr: P({ label: 'Порог', unit: 'дБ' }),
  ratio: P({ label: 'Степень', unit: ':1', log: 1 }),
  att: P({ label: 'Атака', unit: 'мс', log: 1 }),
  rel: P({ label: 'Релиз', unit: 'мс', log: 1 }),
  makeup: P({ label: 'Добавить', unit: 'дБ', signed: 1, bipolar: 1 }) } });
M.mb.mbb = Array.from({ length: MB_MAX }, mbBand);
M.mb.sel = 0; M.mb.hov = -1; M.mb.solo = null;
const mbCount = () => M.mb.p.count.v;
const MB_NAMES = { 4: ['Низ', 'Середина', 'Присутствие', 'Верх'], 5: ['Гул', 'Низ', 'Середина', 'Присутствие', 'Верх'], 6: ['Гул', 'Низ', 'Низ-сер.', 'Середина', 'Присутствие', 'Воздух'] };
const mbName = i => (MB_NAMES[mbCount()] || [])[i] || 'Полоса ' + (i + 1);

// Resonance suppressor: six dynamic narrow cuts in `rb`.
const resBand = () => ({ on: false, p: {
  f: P({ label: 'Частота', unit: 'Гц', log: 1 }),
  q: P({ label: 'Ширина Q', log: 1, fmt: v => v.toFixed(1) }) } });
M.res.rb = Array.from({ length: RES_N }, resBand);
M.res.sel = 0; M.res.hov = -1;

// Ranges, defaults and on/off by default come from schema.js, generated from the backend's own
// validation (crates/chainstate): a slider can never offer what the backend would clamp away.
(function fromSchema() {
  const S = window.VC_SCHEMA;
  const fit = (p, r, d) => { if (r) { p.min = r[0]; p.max = r[1]; } if (d !== undefined) p.def = p.v = d; };
  const fitAll = (ps, ranges, d) => Object.entries(ps).forEach(([k, p]) => fit(p, ranges[k], d[k]));
  MODS.forEach(m => { const d = S.defaults[m.id]; m.on = d.enabled; if (m.p) fitAll(m.p, S.ranges[m.id] || {}, d); });
  M.eq.bands.forEach((b, i) => fitAll(b.p, S.bandRanges.eq, S.defaults.eq.bands[i]));
  M.mb.mbb.forEach((b, i) => fitAll(b.p, S.bandRanges.mb, S.defaults.mb.bands[i]));
  M.res.rb.forEach((b, i) => { fitAll(b.p, S.bandRanges.res, S.defaults.res.bands[i]); b.on = S.defaults.res.bands[i].on; });
  M.mb.p.count.choices = Object.keys(S.mbCrossovers).map(Number);
  M.mb.xo = S.defaults.mb.xo.slice();
})();
const resOnCount = () => M.res.rb.filter(b => b.on).length;

function fmt(p) {
  const v = p.v;
  if (p.fmt) return p.fmt(v);
  if (p.labels) return p.labels[v] || v;
  if (p.choices) return typeof v === 'number' ? v + ' ' + p.unit : v;
  switch (p.unit) {
    case 'Гц': return v >= 1000 ? String(+(v / 1000).toFixed(v >= 10000 ? 1 : 2)) + ' кГц' : Math.round(v) + ' Гц';
    case 'мс': return (v < 10 ? v.toFixed(1) : Math.round(v)) + ' мс';
    case 'дБ': { if (Math.abs(v) < 0.05) return '0.0 дБ'; const s = (Math.abs(v) < 10 ? Math.abs(v).toFixed(1) : Math.abs(v).toFixed(0)); return (v < 0 ? '−' : p.signed ? '+' : '') + s + ' дБ'; }
    case '%': return Math.round(v) + ' %';
    case ':1': return (v < 10 ? v.toFixed(1) : Math.round(v)) + ':1';
    default: return (p.bipolar && v > 0.5 ? '+' : '') + Math.round(v).toString().replace('-', '−');
  }
}
const fmtDb = v => (v > 0 ? '+' : v < 0 ? '−' : '') + Math.abs(v).toFixed(1) + ' дБ';

// ---------- filter math for drawing curves ----------
let SR = 48000;
function coef(type, f, g, q) {
  const A = 10 ** (g / 40), w = 2 * Math.PI * f / SR, cs = Math.cos(w), sn = Math.sin(w), al = sn / (2 * q); let b0, b1, b2, a0, a1, a2;
  if (type === 'pk') { const m = w >= 0.15 && matchedBell(w, q, A); if (m) return m; b0 = 1 + al * A; b1 = -2 * cs; b2 = 1 - al * A; a0 = 1 + al / A; a1 = -2 * cs; a2 = 1 - al / A; }
  else { const m = w >= 0.15 && matchedShelf(type === 'hs', w, q, A); if (m) return m; const sA = 2 * Math.sqrt(A) * al;
    if (type === 'ls') { b0 = A * ((A + 1) - (A - 1) * cs + sA); b1 = 2 * A * ((A - 1) - (A + 1) * cs); b2 = A * ((A + 1) - (A - 1) * cs - sA); a0 = (A + 1) + (A - 1) * cs + sA; a1 = -2 * ((A - 1) + (A + 1) * cs); a2 = (A + 1) + (A - 1) * cs - sA; }
    else { b0 = A * ((A + 1) + (A - 1) * cs + sA); b1 = -2 * A * ((A - 1) + (A + 1) * cs); b2 = A * ((A + 1) + (A - 1) * cs - sA); a0 = (A + 1) - (A - 1) * cs + sA; a1 = 2 * ((A - 1) - (A + 1) * cs); a2 = (A + 1) - (A - 1) * cs - sA; } }
  return [b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0];
}
// The DSP's bell above ~1 kHz (dsp/util.rs peaking_matched, Vicanek 2016): keeps the analog width near Nyquist.
function iiPoles(wp, z) {
  const e = Math.exp(-z * wp);
  return [z <= 1 ? -2 * e * Math.cos(Math.sqrt(1 - z * z) * wp) : -2 * e * Math.cosh(Math.sqrt(z * z - 1) * wp), e * e];
}
function zerosFromSquared(B0, B1, B2, a1, a2) {
  if (!(B0 >= 0 && B1 >= 0)) return null;
  const W = 0.5 * (Math.sqrt(B0) + Math.sqrt(B1)), d = W * W + B2;
  if (!(d >= 0)) return null;
  const b0 = 0.5 * (W + Math.sqrt(d));
  return b0 > 0 ? [b0, 0.5 * (Math.sqrt(B0) - Math.sqrt(B1)), -B2 / (4 * b0), a1, a2] : null;
}
function matchedBell(w0, q, A) {
  const g2 = A ** 4, [a1, a2] = iiPoles(w0, 1 / (2 * q * A));
  const A0 = (1 + a1 + a2) ** 2, A1 = (1 - a1 + a2) ** 2, A2 = -4 * a2;
  const p1 = Math.sin(w0 / 2) ** 2, p0 = 1 - p1, p2 = 4 * p0 * p1;
  const r1 = (A0 * p0 + A1 * p1 + A2 * p2) * g2, r2 = (-A0 + A1 + 4 * (p0 - p1) * A2) * g2;
  const B2 = (r1 - r2 * p1 - A0) / (4 * p1 * p1), B1 = r2 + A0 + 4 * (p1 - p0) * B2;
  return zerosFromSquared(A0, B1, B2, a1, a2);
}
// The DSP's shelf above ~1 kHz (dsp/util.rs shelf_matched): same limits, same three matched points.
function matchedShelf(high, w0, q, A) {
  const s = Math.sqrt(A), wp = high ? w0 * s : w0 / s, wz = high ? w0 / s : w0 * s;
  if (q > 2 || wp > 2.6) return null;
  const an = w => { const x2 = (w / w0) ** 2, k = A * x2 / (q * q), n = (1 - A * x2) ** 2 + k, d = (A - x2) ** 2 + k; return A * A * (high ? n / d : d / n); };
  const [a1, a2] = iiPoles(wp, 1 / (2 * q)), c0 = (1 + a1 + a2) ** 2, c1 = (1 - a1 + a2) ** 2, c2 = -4 * a2;
  const B0 = an(0) * c0, B1 = an(Math.PI) * c1, wm = Math.min(wz, 2.6);
  const p1 = Math.sin(wm / 2) ** 2, p0 = 1 - p1, p2 = 4 * p0 * p1;
  return zerosFromSquared(B0, B1, (an(wm) * (c0 * p0 + c1 * p1 + c2 * p2) - B0 * p0 - B1 * p1) / p2, a1, a2);
}
function magDb([b0, b1, b2, a1, a2], f) {
  const w = 2 * Math.PI * f / SR, c1 = Math.cos(w), s1 = Math.sin(w), c2 = Math.cos(2 * w), s2 = Math.sin(2 * w);
  const nr = b0 + b1 * c1 + b2 * c2, ni = b1 * s1 + b2 * s2, dr = 1 + a1 * c1 + a2 * c2, di = a1 * s1 + a2 * s2;
  return 10 * Math.log10((nr * nr + ni * ni) / (dr * dr + di * di));
}
const bandDb = (b, f) => !b.on || Math.abs(b.p.g.v) < 0.01 || f >= SR * 0.5 ? 0 : magDb(coef(b.type, Math.min(b.p.f.v, SR * 0.45), b.p.g.v, b.p.q.v), f);
const hpfRaw = f => -10 * Math.log10(1 + (M.hpf.p.freq.v / f) ** (2 * M.hpf.p.slope.v / 6));
function compOut(x, thr, ratio, knee) { const d = x - thr; if (2 * d < -knee) return x; if (knee > 0 && 2 * Math.abs(d) <= knee) return x + (1 / ratio - 1) * (d + knee / 2) ** 2 / (2 * knee); return thr + d / ratio; }

// ---------- live data from the engine ----------
const HN = 240, NB = SCH.spectrum.bins, FB = Array.from({ length: NB }, (_, i) => SCH.spectrum.fMin * (SCH.spectrum.fMax / SCH.spectrum.fMin) ** (i / (NB - 1)));
const BEF = new Float32Array(NB).fill(-100), AFT = new Float32Array(NB).fill(-100), NZF = new Float32Array(NB).fill(-100);
const tBEF = new Float32Array(NB).fill(-100), tAFT = new Float32Array(NB).fill(-100);
const S = { g: {}, gs: {}, hist: [], pk: { in: 0, hp: 0, cb: 0, fsIn: 0, fsHp: 0 }, clipT: 0, inL: -120, hpL: -120, cbL: -120, outL: -120, m: null, lastMeters: 0, nzInit: false };
MODS.forEach(m => { S.g[m.id] = 0; S.gs[m.id] = 0; });
S.mbg = new Array(MB_MAX).fill(0); S.mbs = new Array(MB_MAX).fill(0);
S.rsg = new Array(RES_N).fill(0); S.rss = new Array(RES_N).fill(0);
const C = { bypass: false, cableMuted: false };
let holding = false;
const live = () => !C.bypass;

function onMeters(m) {
  S.m = m; S.lastMeters = performance.now();
  if (m.sampleRate) SR = m.sampleRate;
  trackDropouts(m);
  const gr = m.gainReduction || [];
  MODS.forEach(md => { S.g[md.id] = -Math.abs(+gr[STAGE[md.id]] || 0); });
  // The leveler both raises and lowers: its "reduction" is negative while it raises the voice.
  S.g.lev = -(+gr[STAGE.lev] || 0);
  const mg = m.mbGainReduction || [], rg = m.resGainReduction || [];
  for (let i = 0; i < MB_MAX; i++) S.mbg[i] = -Math.abs(+mg[i] || 0);
  for (let i = 0; i < RES_N; i++) S.rsg[i] = -Math.abs(+rg[i] || 0);
  S.inL = m.inputPeakDb; S.hpL = m.monitorPeakDb; S.cbL = m.cablePeakDb;
  if (m.inputClip) S.clipT = 1;
  // Chain output level: undo the output's own volume to compare with the limiter ceiling.
  const out = ST.monitorEnabled ? m.monitorPeakDb - ST.monitorGainDb : ST.cableEnabled && !C.cableMuted ? m.cablePeakDb - ST.cableGainDb : NaN;
  S.outL = out;
  S.hist.push({ i: m.inputPeakDb, r: m.inputRmsDb, o: out, go: S.g.gate > -1, gg: S.g.gate, c: S.g.comp, l: S.g.lim, b: S.g.breath, lv: S.g.lev, ny: S.g.ny });
  if (S.hist.length > HN) S.hist.shift();
  const sb = m.spectrumBefore, sa = m.spectrumAfter;
  if (sb && sb.length === NB) {
    tBEF.set(sb);
    // Noise floor estimate for the noise-reduction view: follow minima fast, rise slowly.
    for (let i = 0; i < NB; i++) { const v = sb[i]; NZF[i] = !S.nzInit ? v : v < NZF[i] ? NZF[i] + (v - NZF[i]) * 0.3 : NZF[i] + Math.min(v - NZF[i], 0.08); }
    S.nzInit = true;
  }
  if (sa && sa.length === NB) tAFT.set(sa);
  wfPush(m);
}

function smooth(dt) {
  for (let i = 0; i < NB; i++) { BEF[i] += (tBEF[i] - BEF[i]) * 0.45; AFT[i] += (tAFT[i] - AFT[i]) * 0.45; }
  MODS.forEach(m => { S.gs[m.id] += (S.g[m.id] - S.gs[m.id]) * clamp(dt * 12, 0, 1); });
  for (let i = 0; i < MB_MAX; i++) S.mbs[i] += (S.mbg[i] - S.mbs[i]) * clamp(dt * 12, 0, 1);
  for (let i = 0; i < RES_N; i++) S.rss[i] += (S.rsg[i] - S.rss[i]) * clamp(dt * 12, 0, 1);
  S.clipT = Math.max(0, S.clipT - dt);
}

// ---------- sending changes: coalesced, ~30 Hz, the latest value always goes out ----------
const pend = new Map();
const queue = (key, job) => pend.set(key, job);
// Resolves once everything queued so far has reached the backend (saving and export wait for it).
function flush() {
  if (!pend.size) return Promise.resolve();
  const jobs = [...pend.values()]; pend.clear();
  return Promise.all(jobs.map(job => Promise.resolve().then(job).catch(e => toast(errText(e)))));
}
setInterval(flush, 33);
const sendOn = id => queue(id + '.on', () => VC.setModule(id, M[id].on));
const sendParam = (id, key) => queue(id + '.' + key, () => VC.setParam(id, key, M[id].p[key].v));
const sendBand = i => queue('eq.b' + i, () => { const b = M.eq.bands[i]; return VC.setEqBand(i, b.p.f.v, b.p.g.v, b.p.q.v); });
const eqBandsJson = () => M.eq.bands.map(b => ({ f: b.p.f.v, g: b.p.g.v, q: b.p.q.v, on: b.on }));
const sendEqOn = () => queue('eq.bands', () => VC.setParam('eq', 'bands', eqBandsJson()));
const mbBandsJson = () => M.mb.mbb.map(b => ({ on: b.on, thr: b.p.thr.v, ratio: b.p.ratio.v, att: b.p.att.v, rel: b.p.rel.v, makeup: b.p.makeup.v }));
const sendMbXo = () => queue('mb.xo', () => VC.setParam('mb', 'xo', M.mb.xo.slice()));
const sendMbBands = () => queue('mb.bands', () => VC.setParam('mb', 'bands', mbBandsJson()));
// A new band count resets the crossovers on the backend, so the count must land before crossovers and bands.
function sendMbAll() {
  pend.delete('mb.xo'); pend.delete('mb.bands');
  queue('mb.count', () => VC.setParam('mb', 'count', M.mb.p.count.v).then(() => VC.setParam('mb', 'xo', M.mb.xo.slice())).then(() => VC.setParam('mb', 'bands', mbBandsJson())));
}
const resBandsJson = () => M.res.rb.map(b => ({ f: b.p.f.v, q: b.p.q.v, on: b.on }));
const sendResBands = () => queue('res.bands', () => VC.setParam('res', 'bands', resBandsJson()));
function sendModule(m) {
  sendOn(m.id);
  if (m.p) Object.keys(m.p).forEach(k => sendParam(m.id, k));
  if (m.bands) { m.bands.forEach((_, i) => sendBand(i)); sendEqOn(); }
  if (m.id === 'mb') sendMbAll();
  if (m.id === 'res') sendResBands();
}
// Solo is a listening aid: it goes out at once, is never saved and is dropped whenever the context changes.
function setSolo(id, idx) {
  const m = M[id]; if (!m || m.solo === idx) return;
  m.solo = idx;
  VC.setParam(id, 'solo', idx).catch(e => toast(errText(e)));
  if (typeof updSolo === 'function') updSolo();
}
const clearSolo = () => { setSolo('eq', null); setSolo('mb', null); };
const sendCtl = (name, value) => queue('ctl.' + name, () => VC.setControl(name, value));

// ---------- chain state <-> model ----------
// The last whole chain the backend sent: keeps fields the UI does not model when a whole chain goes back via set_chain.
let baseChain = null;
// EQ and de-esser before the compressors (false) or after them, as in a broadcast rack (true).
let postTone = false;
const clone = o => JSON.parse(JSON.stringify(o));
function applyChain(ch) {
  if (!ch) return;
  baseChain = clone(ch);
  if (!!ch.post_tone !== postTone) { postTone = !!ch.post_tone; if ($('#chain').childElementCount) rebuildChain(); }
  if (ch.nr && !!ch.nr.post !== !!M.nr.p.post.v) { M.nr.p.post.v = !!ch.nr.post; if ($('#chain').childElementCount) rebuildChain(); }
  MODS.forEach(m => {
    const s = ch[m.id]; if (!s) return;
    m.on = s.enabled !== false;
    if (m.p) Object.keys(m.p).forEach(k => { if (s[k] !== undefined && s[k] !== null) m.p[k].v = s[k]; });
    if (m.bands && Array.isArray(s.bands)) s.bands.forEach((b, i) => { const t = m.bands[i]; if (t) { t.p.f.v = b.f; t.p.g.v = b.g; t.p.q.v = b.q; t.on = b.on !== false; } });
    if (m.id === 'mb') {
      if (Array.isArray(s.xo)) s.xo.forEach((x, i) => { if (i < 5 && Number.isFinite(x)) m.xo[i] = x; });
      if (Array.isArray(s.bands)) s.bands.forEach((b, i) => {
        const t = m.mbb[i]; if (!t || !b) return;
        t.on = b.on !== false;
        ['thr', 'ratio', 'att', 'rel', 'makeup'].forEach(k => { if (Number.isFinite(b[k])) t.p[k].v = b[k]; });
      });
      if (m.sel >= m.p.count.v) m.sel = 0;
    }
    if (m.id === 'res' && Array.isArray(s.bands)) s.bands.forEach((b, i) => {
      const t = m.rb[i]; if (!t || !b) return;
      t.on = !!b.on;
      if (Number.isFinite(b.f)) t.p.f.v = b.f;
      if (Number.isFinite(b.q)) t.p.q.v = b.q;
    });
  });
}
function chainSnapshot() {
  const out = {};
  MODS.forEach(m => {
    const s = { enabled: m.on };
    if (m.p) Object.entries(m.p).forEach(([k, p]) => s[k] = p.v);
    if (m.bands) s.bands = eqBandsJson();
    if (m.id === 'mb') { s.xo = m.xo.slice(); s.bands = mbBandsJson(); }
    if (m.id === 'res') s.bands = resBandsJson();
    out[m.id] = s;
  });
  out.post_tone = postTone;
  return out;
}
function fullChain() {
  const snap = chainSnapshot(), out = baseChain ? clone(baseChain) : {};
  Object.keys(snap).forEach(id => { if (id === 'post_tone') { out[id] = snap[id]; return; } out[id] = Object.assign(out[id] && typeof out[id] === 'object' ? out[id] : {}, snap[id]); });
  return out;
}

// ---------- macros (same formulas as the backend's apply_macros) ----------
const B = () => M.eq.bands;
const MACROS = [
  { mod: 'nr', name: 'Шумодав', desc: 'Гул, шипение, вентилятор — находит и убирает сам', p: P({ min: 0, max: 100, def: 40, unit: '%' }),
    apply: v => { M.nr.on = v > 0; M.nr.p.amt.v = v; }, send: () => { sendOn('nr'); sendParam('nr', 'amt'); },
    read: () => M.nr.on ? M.nr.p.amt.v : 0, act: () => S.gs.nr },
  { mod: 'gate', name: 'Тишина в паузах', desc: 'Глушит клавиатуру и дыхание между фразами', p: P({ min: 0, max: 100, def: 40, unit: '%' }),
    apply: v => { M.gate.on = v > 0; M.gate.p.thr.v = -80 + v * 0.5; M.gate.p.range.v = -(10 + v * 0.4); }, send: () => { sendOn('gate'); sendParam('gate', 'thr'); sendParam('gate', 'range'); },
    read: () => M.gate.on ? clamp((M.gate.p.thr.v + 80) / 0.5, 0, 100) : 0, act: () => S.gs.gate },
  { mod: 'eq', name: 'Тембр', desc: 'Влево — темнее и мягче, вправо — ярче и разборчивее', p: P({ min: -100, max: 100, def: 0, unit: '', bipolar: 1 }),
    apply: v => { const b = B(); M.eq.on = true; b[0].p.g.v = -v * 0.03; b[2].p.g.v = v * 0.06; b[3].p.g.v = v * 0.05; }, send: () => { sendOn('eq'); [0, 2, 3].forEach(sendBand); },
    read: () => clamp(B()[2].p.g.v / 0.06, -100, 100),
    act: () => M.eq.on ? B()[2].p.g.v : 0, actFmt: v => (v < 0 ? '−' : '+') + Math.abs(v).toFixed(1) + ' дБ на ' + fmt(B()[2].p.f) },
  { mod: 'comp', name: 'Ровная громкость', desc: 'Тихие слова громче, громкие — тише', p: P({ min: 0, max: 100, def: 50, unit: '%' }),
    apply: v => { const c = M.comp.p; M.comp.on = v > 0; c.thr.v = -6 - v * 0.3; c.ratio.v = 1.2 + v * 0.06; c.makeup.v = +(-c.thr.v * (1 - 1 / c.ratio.v) * 0.5).toFixed(1); },
    send: () => { sendOn('comp'); ['thr', 'ratio', 'makeup'].forEach(k => sendParam('comp', k)); },
    read: () => M.comp.on ? clamp((-6 - M.comp.p.thr.v) / 0.3, 0, 100) : 0, act: () => S.gs.comp },
  { mod: 'deess', name: 'Мягкие шипящие', desc: 'Смягчает резкие «с», «ш», «щ»', p: P({ min: 0, max: 100, def: 40, unit: '%' }),
    apply: v => { M.deess.on = v > 0; M.deess.p.range.v = -v * 0.15; M.deess.p.thr.v = -12 - v * 0.25; }, send: () => { sendOn('deess'); sendParam('deess', 'range'); sendParam('deess', 'thr'); },
    read: () => M.deess.on ? clamp(-M.deess.p.range.v / 0.15, 0, 100) : 0, act: () => S.gs.deess },
  { mod: 'sat', name: 'Теплота', desc: 'Плотный «дорогой» звук, как с ленты', p: P({ min: 0, max: 100, def: 20, unit: '%' }),
    apply: v => { M.sat.on = v > 0; M.sat.p.drive.v = v; M.sat.p.mix.v = 30 + v * 0.5; }, send: () => { sendOn('sat'); sendParam('sat', 'drive'); sendParam('sat', 'mix'); },
    read: () => M.sat.on ? M.sat.p.drive.v : 0,
    act: () => M.sat.on ? M.sat.p.drive.v / 100 * M.sat.p.mix.v / 100 * 6 : 0, actFmt: v => v < 0.05 ? 'выключена' : '+' + v.toFixed(1) + ' дБ гармоник' },
];

// Built-in module preset values, for highlighting the matching chip (the backend list has names only).
// They come from schema.js, generated from the same Rust presets the backend loads.
const MPV = Object.fromEntries(Object.entries((window.VC_SCHEMA || {}).modulePresets || {})
  .map(([id, list]) => [id, Object.fromEntries(list.map(p => [p.name, p.values]))]));
const near = (a, b) => typeof b === 'number' ? Math.abs(a - b) <= Math.max(0.01, Math.abs(b) * 0.002) : a === b;
const MBK = ['thr', 'ratio', 'att', 'rel', 'makeup'];
function mpMatch(m, name) {
  const v = (MPV[m.id] || {})[name]; if (!v) return false;
  if (m.id === 'mb') return m.p.count.v === v.count && near(m.p.mix.v, v.mix) && near(m.p.out.v, v.out)
    && v.xo.slice(0, v.count - 1).every((x, i) => near(m.xo[i], x))
    && v.bands.slice(0, v.count).every((q, i) => m.mbb[i].on === q.on && MBK.every(k => near(m.mbb[i].p[k].v, q[k])));
  if (m.id === 'res') return ['depth', 'sens', 'speed'].every(k => near(m.p[k].v, v[k]))
    && v.bands.every((b, i) => m.rb[i].on === b.on && near(m.rb[i].p.f.v, b.f) && near(m.rb[i].p.q.v, b.q));
  if (m.id === 'eq') return v.bands.every((b, i) => m.bands[i].on === b.on && near(m.bands[i].p.f.v, b.f) && near(m.bands[i].p.g.v, b.g) && near(m.bands[i].p.q.v, b.q));
  return Object.entries(v).every(([k, x]) => m.p[k] && near(m.p[k].v, x));
}

// ---------- preset state ----------
let presetName = '', dirty = false, selMod = 'nr';
let chainPresets = [];
const MPL = {};        // module id -> [{name, description, builtin}]
const mpActive = {};   // module id -> name of the user preset loaded last (until the module is edited)
const ST = { inputId: null, inputChannel: null, monitorId: null, cableId: null, mode: 'shared', bufferFrames: 128, asioDriver: null, asioInput: 0, asioOutput: 0, inputGainDb: 0, monitorEnabled: true, monitorGainDb: -6, monitorRaw: false, cableEnabled: true, cableGainDb: 0 };
let DEV = { inputs: [], outputs: [], cable: null, asio: [] };
let ASIO = null;       // what the running ASIO driver reported: channel names, real buffer, rate

function setDirty(d) { dirty = d; $('#presetDirty').hidden = !d; }
function setPresetName(n) { presetName = n || 'Свои настройки'; $('#presetName').textContent = presetName; }
function edited(id) { if (id) mpActive[id] = null; setDirty(true); refreshAll(); }
function chainLoaded(ch, name) {
  pend.clear();
  clearSolo();
  applyChain(ch);
  MODS.forEach(m => mpActive[m.id] = null);
  if (name !== undefined) { setPresetName(name); setDirty(false); }
  refreshAll();
  if (!$('#view-detail').hidden) renderParams();
}

function nameInput(value, onSave, cls) {
  const el = document.createElement('input');
  el.className = 'name-in' + (cls ? ' ' + cls : ''); el.value = value; el.maxLength = 64; el.spellcheck = false;
  let done = false;
  const finish = ok => { if (done) return; done = true; const v = el.value.trim(); onSave(ok && v ? v : null); };
  el.addEventListener('keydown', e => { if (e.key === 'Enter') finish(true); else if (e.key === 'Escape') finish(false); e.stopPropagation(); });
  el.addEventListener('blur', () => finish(false));
  el.addEventListener('click', e => e.stopPropagation());
  setTimeout(() => { el.focus(); el.select(); }, 0);
  return el;
}
function freeName(list, base) { let i = 1; while (list.some(p => p.name === base + ' ' + i)) i++; return base + ' ' + i; }

function buildMenu() {
  const m = $('#presetMenu'), builtin = chainPresets.filter(p => p.builtin), own = chainPresets.filter(p => !p.builtin);
  const item = p => `<button class="m-i" data-n="${esc(p.name)}"><b>${esc(p.name)}</b><span>${esc(p.description || '')}</span></button>`;
  m.innerHTML = '<div class="m-h">Пресеты</div>' + builtin.map(item).join('') +
    (own.length ? '<div class="m-sep"></div><div class="m-h">Мои</div>' + own.map(item).join('') : '') +
    '<div class="m-sep"></div><button class="m-i" data-save="1"><b>Сохранить текущие настройки…</b><span>Появятся в этом списке</span></button>' +
    '<button class="m-i" data-files="1"><b>Импорт и экспорт…</b><span>Пресеты в файл и из файла</span></button>';
  m.onclick = e => {
    const b = e.target.closest('.m-i'); if (!b) return;
    e.stopPropagation();
    if (b.dataset.files) { m.hidden = true; openSettings('pre'); return; }
    if (b.dataset.save) {
      const wrap = document.createElement('div'); wrap.className = 'm-save';
      const def = dirty || !presetName || chainPresets.some(p => p.builtin && p.name === presetName) ? freeName(chainPresets, 'Мой голос') : presetName;
      wrap.appendChild(nameInput(def, name => { m.hidden = true; if (name) saveChainPreset(name); }));
      b.replaceWith(wrap);
      return;
    }
    m.hidden = true;
    loadChainPreset(b.dataset.n);
  };
}
function buildChips() {
  const list = chainPresets.filter(p => p.builtin);
  $('#chips').innerHTML = list.map(p => `<button class="chip" data-n="${esc(p.name)}" title="${esc(p.description || '')}">${esc(p.name)}</button>`).join('');
  $('#chips').onclick = e => { const b = e.target.closest('.chip'); if (b) loadChainPreset(b.dataset.n); };
  updChips();
}
const updChips = () => $$('.chip').forEach(c => c.classList.toggle('on', c.dataset.n === presetName && !dirty));

function loadChainPreset(name) {
  pend.clear();
  VC.loadPreset('chain', name).then(ch => { chainLoaded(ch, name); toast('Пресет «' + name + '»'); }).catch(e => toast(errText(e)));
}
function saveChainPreset(name) {
  flush().then(() => VC.savePreset('chain', name)).then(list => {
    chainPresets = list || chainPresets; buildMenu(); buildChips();
    setPresetName(name); setDirty(false); updChips(); toast('Сохранено как «' + name + '»');
  }).catch(e => toast(errText(e)));
}

// ---------- knobs ----------
const pt = (a, r) => { const t = a * Math.PI / 180; return [50 + r * Math.sin(t), 50 - r * Math.cos(t)]; };
function arc(a0, a1, r) { if (a1 < a0) [a0, a1] = [a1, a0]; const [x0, y0] = pt(a0, r), [x1, y1] = pt(a1, r); return `M${x0.toFixed(2)} ${y0.toFixed(2)}A${r} ${r} 0 ${a1 - a0 > 180 ? 1 : 0} 1 ${x1.toFixed(2)} ${y1.toFixed(2)}`; }
const norm = p => clamp(p.log ? Math.log(p.v / p.min) / Math.log(p.max / p.min) : (p.v - p.min) / (p.max - p.min), 0, 1);
function setNorm(p, n) { n = clamp(n, 0, 1); p.v = p.log ? p.min * (p.max / p.min) ** n : p.min + n * (p.max - p.min); }

function knob(p, o = {}) {
  const size = o.size || 60, el = document.createElement('div');
  el.className = 'knob'; el.style.setProperty('--c', o.color || '#ededed');
  el.innerHTML = `<svg viewBox="0 0 100 100" width="${size}" height="${size}"><path class="k-trk" d="${arc(-135, 135, 40)}"/><path class="k-val"/><circle class="k-cap" cx="50" cy="50" r="28"/><line class="k-ptr" x1="50" y1="35" x2="50" y2="25"/></svg>` + (o.bare ? '' : `<div class="k-v"></div><div class="k-l">${esc(p.label)}</div>`);
  const svg = el.firstChild, val = svg.querySelector('.k-val'), ptr = svg.querySelector('.k-ptr'), kv = el.querySelector('.k-v');
  function update() { const a = -135 + 270 * norm(p), a0 = p.bipolar ? 0 : -135; val.setAttribute('d', Math.abs(a - a0) < 0.6 ? '' : arc(a0, a, 40)); ptr.setAttribute('transform', `rotate(${a.toFixed(1)} 50 50)`); if (kv) kv.textContent = fmt(p); }
  const fire = () => { update(); o.onInput && o.onInput(p.v); };
  svg.addEventListener('pointerdown', e => {
    e.preventDefault(); svg.setPointerCapture(e.pointerId); const sy = e.clientY, sn = norm(p); el.classList.add('drag');
    const mv = ev => { setNorm(p, sn + (sy - ev.clientY) / (ev.shiftKey ? 900 : 180)); fire(); };
    const up = () => { el.classList.remove('drag'); svg.removeEventListener('pointermove', mv); svg.removeEventListener('pointerup', up); svg.removeEventListener('pointercancel', up); };
    svg.addEventListener('pointermove', mv); svg.addEventListener('pointerup', up); svg.addEventListener('pointercancel', up);
  });
  svg.addEventListener('wheel', e => { e.preventDefault(); setNorm(p, norm(p) - Math.sign(e.deltaY) * (e.shiftKey ? 0.004 : 0.02)); fire(); }, { passive: false });
  svg.addEventListener('dblclick', () => { p.v = p.def; fire(); });
  el.title = (p.label || '') + ': тяни вверх-вниз или крути колесом. Shift — точнее, двойной клик — сброс.';
  update();
  return { el, update };
}
function segCtl(p, onInput) {
  const el = document.createElement('div'); el.className = 'pseg';
  el.innerHTML = `<div class="k-l">${esc(p.label)}</div><div class="seg full"></div>`;
  const s = el.lastChild, bs = p.choices.map(c => { const b = document.createElement('button'); b.textContent = p.labels ? p.labels[c] : typeof c === 'number' ? c + ' ' + p.unit : c; b.onclick = () => { p.v = c; update(); onInput && onInput(); }; s.appendChild(b); return [b, c]; });
  function update() { bs.forEach(([b, c]) => b.classList.toggle('on', c === p.v)); }
  update(); return { el, update };
}

// ---------- simple view: macro cards ----------
const MK = [];
function buildMacros() {
  const box = $('#macros');
  MACROS.forEach(mc => {
    const mod = M[mc.mod], card = document.createElement('div'); card.className = 'mc'; card.style.setProperty('--c', mod.color);
    const k = knob(mc.p, { size: 84, color: mod.color, bare: true, onInput: v => { mc.apply(v); mc.send(); mpActive[mc.mod] = null; setDirty(true); refreshAll(mc); } });
    card.innerHTML = `<div class="mc-k"></div><div><div class="mc-t"><i></i>${esc(mc.name)}</div><div class="mc-d">${esc(mc.desc)}</div><div class="mc-v"></div><div class="mc-a"><div class="mc-ab"><i></i></div><span></span></div><button class="mc-more">Тонко настроить →</button></div>`;
    card.querySelector('.mc-k').appendChild(k.el);
    card.querySelector('.mc-more').onclick = () => { selMod = mc.mod; setView('detail'); };
    box.appendChild(card);
    MK.push({ mc, k, card, v: card.querySelector('.mc-v'), ab: card.querySelector('.mc-ab i'), as: card.querySelector('.mc-a span') });
  });
}
const toneLabel = v => Math.abs(v) < 3 ? 'Нейтрально' : (v > 0 ? 'Ярче ' : 'Темнее ') + Math.round(Math.abs(v));
function updMacros(skip) {
  MK.forEach(o => {
    if (o.mc !== skip) { o.mc.p.v = o.mc.read(); o.k.update(); }
    const v = o.mc.p.v;
    o.v.textContent = o.mc.p.bipolar ? toneLabel(v) : v < 0.5 ? 'Выкл' : Math.round(v) + ' %';
    o.card.classList.toggle('off', !o.mc.p.bipolar && v < 0.5);
  });
}
function updMacroAct() {
  MK.forEach(o => {
    const a = live() ? o.mc.act() || 0 : 0;
    o.ab.style.width = clamp(Math.abs(a) / (o.mc.actFmt ? 6 : 24), 0, 1) * 100 + '%';
    o.as.textContent = o.mc.actFmt ? o.mc.actFmt(a) : Math.abs(a) < 0.1 ? 'сейчас не вмешивается' : 'сейчас −' + Math.abs(a).toFixed(1) + ' дБ';
  });
}

// ---------- detailed view: chain tiles + editor ----------
// Two groups in processing order: the clean-up first, then tone and loudness.
// The denoiser can also run after the compressors (nr.post): then it sits right after «Воздух».
const chainRows = () => {
  const rows = postTone
    ? [{ label: 'Очистка', ids: ['hpf', 'mic', 'nr', 'gate', 'breath', 'lev', 'res'] }, { label: 'Плотность и тембр', ids: ['comp', 'mb', 'ny', 'eq', 'deess', 'exc', 'sat', 'lim'] }]
    : [{ label: 'Очистка', ids: ['hpf', 'mic', 'nr', 'gate', 'breath', 'lev', 'res', 'deess'] }, { label: 'Тембр', ids: ['eq', 'comp', 'mb', 'ny', 'exc', 'sat', 'lim'] }];
  if (M.nr.p.post.v) { rows[0].ids = rows[0].ids.filter(id => id !== 'nr'); rows[1].ids.splice(rows[1].ids.indexOf('exc') + 1, 0, 'nr'); }
  return rows;
};
function setPostTone(want) {
  if (want === postTone) return;
  postTone = want; rebuildChain(); if (!$('#view-detail').hidden) renderEditor();
  VC.setPostTone(want).then(ch => { quietState(); if (ch) baseChain = clone(ch); setPresetName(''); setDirty(true); histMark(); })
    .catch(e => { toast(errText(e)); postTone = !want; rebuildChain(); if (!$('#view-detail').hidden) renderEditor(); });
}

// ---------- signal path: the chain as a vertical rack in processing order ----------
// A module is "in the rack" while it is on or the user has not removed it. Removing turns it off and hides it;
// ⏻ only bypasses it, so it stays in the list. The engine knows only on/off: the removed set lives in the UI.
const RACK_KEY = 'vc.rack.removed';
const rackRemoved = new Set((() => { try { return JSON.parse(localStorage.getItem(RACK_KEY)) || []; } catch { return []; } })());
const saveRack = () => { try { localStorage.setItem(RACK_KEY, JSON.stringify([...rackRemoved])); } catch { /* private mode */ } };
const inRack = m => m.on || !rackRemoved.has(m.id);
const rackSig = () => chainRows().map(r => r.ids.filter(id => inRack(M[id])).join(',')).join('|');
let rackKey = '', rackReady = false;
const ICON_POWER = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><path d="M8 2v6"/><path d="M4.6 4.6a5 5 0 1 0 6.8 0"/></svg>';
const ICON_X = '<svg viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7"/></svg>';
const ICON_PLUS = '<svg viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M6 1.5v9M1.5 6h9"/></svg>';
function rebuildChain() { rackKey = ''; updTiles(); updTileAct(); }
function buildChain() {
  // A module a preset switched on is back in the rack for good, so bypassing it later keeps it visible.
  // Not before init has loaded the real chain: the built-in defaults would undo the user's removals.
  if (rackReady) {
    let changed = false;
    MODS.forEach(m => { if (m.on && rackRemoved.delete(m.id)) changed = true; });
    if (changed) saveRack();
  }
  rackKey = rackSig();
  const box = $('#chain'); box.innerHTML = '';
  chainRows().forEach(row => {
    const ids = row.ids.filter(id => inRack(M[id]));
    const g = document.createElement('div'); g.className = 'rk-g';
    g.innerHTML = `<span>${esc(row.label)}</span><button class="rk-plus" title="Добавить в «${esc(row.label)}»">${ICON_PLUS}</button>`;
    g.lastChild.onclick = () => openPicker(row.label);
    box.appendChild(g);
    if (!ids.length) { const e = document.createElement('button'); e.className = 'rk-empty'; e.textContent = 'пусто · добавить'; e.onclick = () => openPicker(row.label); box.appendChild(e); }
    ids.forEach(id => {
      const m = M[id], r = document.createElement('div');
      r.className = 'rk'; r.dataset.id = id; r.style.setProperty('--c', m.color);
      r.innerHTML = `<button class="rk-main" title="${esc(m.desc)}"><i class="rk-dot"></i><span class="rk-n"><span>${esc(m.name)}</span><span class="rk-act"><i></i></span></span><span class="rk-v"></span></button><button class="rk-pw">${ICON_POWER}</button><button class="rk-x" title="Убрать из цепочки: ${esc(m.name)}">${ICON_X}</button>`;
      r.querySelector('.rk-main').onclick = () => selectModule(id);
      r.querySelector('.rk-pw').onclick = () => { m.on = !m.on; if (!m.on) setSolo(m.id, null); sendOn(m.id); edited(m.id); };
      r.querySelector('.rk-x').onclick = () => removeModule(id);
      box.appendChild(r);
    });
  });
}
function selectModule(id) {
  if (selMod !== id) clearSolo();
  selMod = id;
  if ($('#view-detail').hidden) setView('detail'); else { renderEditor(); updTiles(); }
}
function removeModule(id) {
  const m = M[id];
  rackRemoved.add(id); saveRack();
  if (selMod === id) {
    const next = chainRows().flatMap(r => r.ids).find(x => x !== id && inRack(M[x]));
    if (next) { clearSolo(); selMod = next; }
  }
  if (m.on) { m.on = false; setSolo(id, null); sendOn(id); edited(id); } else { updTiles(); histMark(); }
  if (!$('#view-detail').hidden) renderEditor();
  toast(m.name + ' убран из цепочки. Вернуть — «Добавить модуль»');
}
function addModule(id) {
  const m = M[id];
  rackRemoved.delete(id); saveRack(); closePicker();
  if (!m.on) { m.on = true; sendOn(id); edited(id); }
  selectModule(id);
}

let pkGroup = null;
function openPicker(group) { pkGroup = group || null; renderPicker(); $('#pk').hidden = false; }
function closePicker() { $('#pk').hidden = true; }
function renderPicker() {
  const rows = chainRows();
  $('#pkF').innerHTML = [null, ...rows.map(r => r.label)].map(g => `<button data-g="${esc(g || '')}" class="${g === pkGroup ? 'on' : ''}">${esc(g || 'Все')}</button>`).join('');
  const list = rows.filter(r => !pkGroup || r.label === pkGroup).flatMap(r => r.ids).map(id => M[id]);
  list.sort((a, b) => inRack(a) - inRack(b));
  $('#pkL').innerHTML = list.map(m => `<div class="pk-i" style="--c:${m.color}"><i></i><div><b>${esc(m.name)}</b><span>${esc(m.desc)}</span></div>${inRack(m) ? '<span class="pk-in">уже в цепочке</span>' : `<button class="btn sm primary" data-add="${m.id}">Добавить</button>`}</div>`).join('');
}
$('#pkF').onclick = e => { const b = e.target.closest('button'); if (b) { pkGroup = b.dataset.g || null; renderPicker(); } };
$('#pkL').onclick = e => { const b = e.target.closest('[data-add]'); if (b) addModule(b.dataset.add); };
$('#pkX').onclick = closePicker;
$('#pk').onclick = e => { if (e.target.id === 'pk') closePicker(); };
$('#rkAdd').onclick = () => openPicker();

function openSettings(sec) { stTab(sec || 'dev'); $('#st').hidden = false; }
function stTab(s) { $$('#stNav button').forEach(b => b.classList.toggle('on', b.dataset.s === s)); $$('.st-p').forEach(p => p.hidden = p.dataset.s !== s); }
$('#stNav').onclick = e => { const b = e.target.closest('button'); if (b) stTab(b.dataset.s); };
$('#stX').onclick = () => { $('#st').hidden = true; };
$('#st').onclick = e => { if (e.target.id === 'st') $('#st').hidden = true; };
$('#setBtn').onclick = () => openSettings('dev');
$('#latChip').onclick = () => openSettings('lat');
$('#cbHow').onclick = () => openSettings('dev');
const tileVal = m => m.id === 'eq' ? m.bands.filter(b => b.on && Math.abs(b.p.g.v) >= 0.1).length + ' из 4 полос'
  : m.id === 'mb' ? mbCount() + (mbCount() === 4 ? ' полосы' : ' полос')
  : m.id === 'res' ? bandsWord(resOnCount())
  : m.id === 'mic' ? (m.p.model.v !== 'none' ? (MIC_MODELS[m.p.model.v] || {}).short || m.p.model.v : m.p.room.v !== 'neutral' ? 'только комната' : 'без коррекции')
  : m.id === 'ny' ? 'подмес ' + fmt(m.p.blend) : fmt(m.p[m.key]);
const micActive = () => M.mic.p.model.v !== 'none' || M.mic.p.room.v !== 'neutral' || M.mic.p.proximity.v > 0.5;
const bandsWord = n => n === 0 ? 'нет полос' : n + (n === 1 ? ' полоса' : n < 5 ? ' полосы' : ' полос');
// How full the activity bar under a tile is, in dB of action for a full bar.
const TILE_FULL = { breath: 20, lev: 12, res: 12, ny: 18 };
function updTiles() {
  if (rackSig() !== rackKey) buildChain();
  const detail = !$('#view-detail').hidden;
  let n = 0, off = 0;
  $$('.rk').forEach(t => {
    const m = M[t.dataset.id]; n++; if (!m.on) off++;
    t.classList.toggle('sel', detail && m.id === selMod); t.classList.toggle('off', !m.on);
    t.querySelector('.rk-v').textContent = m.on ? tileVal(m) : 'в обходе';
    t.querySelector('.rk-pw').title = (m.on ? 'В обход: ' : 'Вернуть в работу: ') + m.name;
  });
  $('#rkCount').textContent = n + ' из ' + MODS.length + (off ? ' · ' + off + ' в обходе' : '');
  updAllBtn();
}
function updTileAct() {
  $$('.rk').forEach(t => {
    const m = M[t.dataset.id]; let a = Math.abs(S.gs[m.id] || 0) / (TILE_FULL[m.id] || 24);
    if (!m.on || !live()) a = 0; else if (m.id === 'eq') a = Math.max(0, ...m.bands.map(b => b.on ? Math.abs(b.p.g.v) : 0)) / 12; else if (m.id === 'hpf') a = 0.25; else if (m.id === 'sat') a = m.p.drive.v / 100;
    else if (m.id === 'exc') a = m.p.mix.v / 100 * (0.4 + 0.6 * m.p.drive.v / 100);
    else if (m.id === 'mic') a = micActive() ? 0.15 + 0.35 * m.p.strength.v / 100 : 0;
    else if (m.id === 'ny') a = a * m.p.blend.v / 100 * 2;
    t.querySelector('.rk-act i').style.width = clamp(a, 0, 1) * 100 + '%';
  });
}

let EK = [], edCv = null;
const modLat = m => m.id === 'lim' && m.on ? m.p.look.v : 0;
function renderEditor() {
  const m = M[selMod], ed = $('#ed'); ed.style.setProperty('--c', m.color);
  ed.innerHTML = `<div class="ed-h"><div class="ed-tl"><i></i><b>${esc(m.name)}</b><span class="chip-s" id="edLat"></span><button class="solo-chip" id="edSolo" hidden title="Выключить соло"></button></div><div class="ed-d">${esc(m.desc)}</div><div class="ed-r">${m.id === 'eq' || m.id === 'deess' ? '<div class="seg" id="edOrd" title="После компрессии — как в эфирной стойке: подъём низа и воздух не выравниваются мультибендом, де-эссер ловит то, что добавили EQ и сжатие. Меняет место эквалайзера и де-эссера вместе"><button data-v="0">до сжатия</button><button data-v="1">после сжатия</button></div>' : ''}<button class="btn sm" id="edReset">Сбросить</button><button class="btn sm" id="edRm" title="Выключить и убрать из списка слева">Убрать</button><button class="sw" id="edOn" title="Включить / в обход"></button></div></div>
    <div class="ed-b"><div class="ed-v"><canvas id="edCv"></canvas><div class="ed-hint">${esc(VIZ[m.id].hint)}</div></div><div class="ed-p" id="edP"></div></div>`;
  $('#edOn').onclick = () => { m.on = !m.on; if (!m.on) setSolo(m.id, null); sendOn(m.id); edited(m.id); };
  $('#edSolo').onclick = () => setSolo(m.id, null);
  $('#edRm').onclick = () => removeModule(m.id);
  const ord = $('#edOrd');
  if (ord) ord.querySelectorAll('button').forEach(b => { b.classList.toggle('on', (b.dataset.v === '1') === postTone); b.onclick = () => setPostTone(b.dataset.v === '1'); });
  $('#edReset').onclick = () => {
    if (m.p) Object.values(m.p).forEach(p => p.v = p.def);
    if (m.bands) m.bands.forEach(b => { b.on = true; Object.values(b.p).forEach(p => p.v = p.def); });
    if (m.mbb) { m.mbb.forEach(b => { b.on = true; Object.values(b.p).forEach(p => p.v = p.def); }); m.xo = XO_DEF[m.p.count.v].slice(); m.sel = 0; }
    if (m.rb) { m.rb.forEach(b => { b.on = false; Object.values(b.p).forEach(p => p.v = p.def); }); m.sel = 0; }
    setSolo(m.id, null);
    m.on = true; sendModule(m); edited(m.id); renderParams(); toast(m.name + ': заводские настройки');
  };
  edCv = $('#edCv'); bindViz(edCv, m); renderParams(); updEditor(); updSolo();
}
// Solo indication in the editor header; clicking the chip turns solo off.
function updSolo() {
  const m = M[selMod], el = $('#edSolo'); if (!el) return;
  const i = m.solo, on = i !== null && i !== undefined;
  el.hidden = !on; $('#ed').classList.toggle('solo', on);
  if (on) {
    const col = m.id === 'eq' ? EQC[i] : MBC[i];
    el.textContent = 'СОЛО · ' + (m.id === 'eq' ? m.bands[i].name : mbName(i)) + '  ✕';
    el.style.setProperty('--sc', col); $('#ed').style.setProperty('--sc', col);
  }
  EK.forEach(k => k.update());
}
// Band on/off and solo buttons under the band tabs (EQ and multiband).
function bandBtns(col, isOn, toggleOn, isSolo, toggleSolo) {
  const row = document.createElement('div'); row.className = 'bbtn'; row.style.setProperty('--c', col);
  row.innerHTML = '<button class="bb-on" title="Двойной клик по точке на графике делает то же самое"><i></i><span></span></button><button class="bb-solo" title="Слышно только эту полосу. Alt + зажать точку на графике — соло, пока держишь"><i></i><span>Соло</span></button>';
  const [bo, bs] = row.children;
  bo.onclick = toggleOn; bs.onclick = toggleSolo;
  const update = () => { const on = isOn(); bo.classList.toggle('on', on); bo.lastChild.textContent = on ? 'Полоса включена' : 'Полоса выключена'; bs.classList.toggle('on', isSolo()); };
  update(); return { el: row, update };
}
function bandTabs(n, sel, name, col, isOn, pick) {
  const tabs = document.createElement('div'); tabs.className = 'seg full';
  for (let i = 0; i < n; i++) {
    const bt = document.createElement('button'); bt.innerHTML = (col ? `<span class="dot" style="background:${col(i)}"></span>` : '') + esc(name(i));
    bt.classList.toggle('on', i === sel); bt.classList.toggle('dim', !isOn(i)); bt.onclick = () => pick(i); tabs.appendChild(bt);
  }
  return tabs;
}
const toggleEqBand = i => { const b = M.eq.bands[i]; b.on = !b.on; sendEqOn(); edited('eq'); renderParams(); };
const toggleMbBand = i => { const b = M.mb.mbb[i]; b.on = !b.on; sendMbBands(); edited('mb'); renderParams(); };
const toggleResBand = i => { const b = M.res.rb[i]; b.on = !b.on; M.res.sel = i; sendResBands(); edited('res'); renderParams(); };
// Rebuilding the panel drops the chips' highlight, so refresh the editor state right after.
function renderParams() { if (buildParams()) updEditor(); }
function buildParams() {
  const m = M[selMod], box = $('#edP'); if (!box) return false; box.innerHTML = ''; EK = [];
  const mp = document.createElement('div'); mp.className = 'mp';
  const list = MPL[m.id] || [];
  mp.innerHTML = '<div class="k-l">Готовые настройки модуля</div><div class="mp-c">' + list.map(p => `<button class="mpc" data-n="${esc(p.name)}" title="${esc(p.description || '')}">${esc(p.name)}</button>`).join('') + '<button class="mpc add" data-add="1" title="Запомнить текущие ручки как пресет">+ Сохранить</button></div>';
  mp.onclick = e => {
    const b = e.target.closest('.mpc'); if (!b) return;
    if (b.dataset.add) {
      b.replaceWith(nameInput(freeName(list, 'Мой'), name => { if (name) saveModulePreset(m, name); else renderParams(); }));
      return;
    }
    loadModulePreset(m, b.dataset.n);
  };
  box.appendChild(mp);
  const g = document.createElement('div'); g.className = 'kgrid';
  if (m.id === 'eq') {
    box.appendChild(bandTabs(4, m.sel, i => m.bands[i].name, null, i => m.bands[i].on, i => { m.sel = i; renderParams(); }));
    const sel = m.sel, b = m.bands[sel];
    const bb = bandBtns(EQC[sel], () => b.on, () => toggleEqBand(sel), () => m.solo === sel, () => setSolo('eq', m.solo === sel ? null : sel));
    box.appendChild(bb.el); EK.push(bb);
    ['f', 'g', 'q'].forEach(k => { const kn = knob(b.p[k], { size: 64, color: EQC[sel], onInput: () => { sendBand(sel); edited('eq'); } }); g.appendChild(kn.el); EK.push(kn); });
    box.appendChild(g);
    const tip = document.createElement('p'); tip.className = 'note dim'; tip.textContent = 'На графике: тяни точку — частота и усиление, колесо мыши — ширина. Над точкой — кнопки ⏻ и соло. Двойной клик по точке — выключить полосу, Alt + зажать точку — слушать только её.'; box.appendChild(tip);
    return true;
  }
  if (m.id === 'mb') {
    const n = mbCount();
    const cs = segCtl(m.p.count, () => {
      const c = m.p.count.v; m.xo = XO_DEF[c].slice();
      if (m.sel >= c) m.sel = 0;
      if (m.solo !== null && m.solo >= c) setSolo('mb', null);
      sendMbAll(); edited('mb'); renderParams();
    });
    cs.el.querySelectorAll('button').forEach(b => b.textContent = b.textContent.trim());
    box.appendChild(cs.el); EK.push(cs);
    const ds = segCtl(m.p.det, () => { sendParam('mb', 'det'); edited('mb'); });
    ds.el.title = 'По пикам — жмёт на каждый всплеск. По среднему (RMS) — следит за общей громкостью полосы, как эфирные мультибенды; короткие пики оставляет лимитеру.';
    box.appendChild(ds.el); EK.push(ds);
    const gg = document.createElement('div'); gg.className = 'kgrid';
    ['mix', 'out', 'link', 'up', 'upthr', 'upgate'].forEach(k => { const kn = knob(m.p[k], { size: 56, color: m.color, onInput: () => { sendParam('mb', k); edited('mb'); } }); gg.appendChild(kn.el); EK.push(kn); });
    box.appendChild(gg);
    const sel = Math.min(m.sel, n - 1), b = m.mbb[sel], [lo, hi] = mbEdges(sel);
    box.appendChild(bandTabs(n, sel, i => String(i + 1), i => MBC[i], i => m.mbb[i].on, i => { m.sel = i; renderParams(); }));
    const rng = document.createElement('div'); rng.className = 'pnum';
    rng.innerHTML = `<span>${esc(mbName(sel))}</span><b>${esc(fmt({ v: lo, unit: 'Гц' }))} – ${esc(fmt({ v: hi, unit: 'Гц' }))}</b>`;
    box.appendChild(rng);
    const bb = bandBtns(MBC[sel], () => b.on, () => toggleMbBand(sel), () => m.solo === sel, () => setSolo('mb', m.solo === sel ? null : sel));
    box.appendChild(bb.el); EK.push(bb);
    MBK.forEach(k => { const kn = knob(b.p[k], { size: 56, color: MBC[sel], onInput: () => { sendMbBands(); edited('mb'); } }); g.appendChild(kn.el); EK.push(kn); });
    box.appendChild(g);
    const tip = document.createElement('p'); tip.className = 'note dim';
    tip.textContent = 'На графике: тяни вертикальные линии — границы полос, тяни полосу вверх-вниз — порог, колесо мыши — степень. Двойной клик — выключить полосу, Alt + зажать — слушать только её.';
    box.appendChild(tip);
    return true;
  }
  if (m.id === 'mic') {
    const ch = k => () => { sendParam('mic', k); edited('mic'); };
    const sw = document.createElement('div'); sw.className = 'pseg';
    sw.innerHTML = '<div class="k-l">Микрофон</div><select class="dd"></select>';
    const sel = sw.lastChild;
    sel.innerHTML = Object.entries(MIC_MODELS).map(([id, v]) => opt(id, v.name, id === m.p.model.v)).join('');
    sel.onchange = () => { m.p.model.v = sel.value; ch('model')(); };
    box.appendChild(sw); EK.push({ update: () => { if (sel.value !== m.p.model.v) sel.value = m.p.model.v; } });
    const rs = segCtl(m.p.room, ch('room'));
    rs.el.querySelectorAll('button').forEach((b, i) => b.title = MIC_ROOMS[m.p.room.choices[i]].name);
    box.appendChild(rs.el); EK.push(rs);
    const rn = document.createElement('div'); rn.className = 'pnum';
    const updRoom = () => { rn.innerHTML = `<span>Комната</span><b>${esc(MIC_ROOMS[m.p.room.v].name)}</b>`; };
    updRoom(); box.appendChild(rn); EK.push({ update: updRoom });
    ['strength', 'proximity'].forEach(k => { const kn = knob(m.p[k], { size: 64, color: m.color, onInput: ch(k) }); g.appendChild(kn.el); EK.push(kn); });
    box.appendChild(g);
    const tip = document.createElement('p'); tip.className = 'note dim';
    tip.textContent = 'Кривые примерные: это типичный характер модели, а не замер именно твоего микрофона. «Близость» убирает лишний низ, когда говоришь вплотную. Если стало хуже — убавь «Силу».';
    box.appendChild(tip);
    return true;
  }
  if (m.id === 'res') {
    const as = segCtl(m.p.auto, () => { sendParam('res', 'auto'); edited('res'); });
    as.el.title = 'Сам ищет, где звенит, и ведёт полосы туда. Номера полос ниже тогда только стартовые точки';
    box.appendChild(as.el); EK.push(as);
    ['depth', 'sens', 'speed'].forEach(k => { const kn = knob(m.p[k], { size: 56, color: m.color, onInput: () => { sendParam('res', k); edited('res'); } }); g.appendChild(kn.el); EK.push(kn); });
    box.appendChild(g);
    const sel = m.sel, b = m.rb[sel];
    box.appendChild(bandTabs(RES_N, sel, i => String(i + 1), i => MBC[i], i => m.rb[i].on, i => { m.sel = i; renderParams(); }));
    const row = document.createElement('div'); row.className = 'bbtn'; row.style.setProperty('--c', MBC[sel]);
    row.innerHTML = '<button class="bb-on" title="Двойной клик по точке на графике делает то же самое"><i></i><span></span></button>';
    const bo = row.firstChild; bo.onclick = () => toggleResBand(sel);
    const upd = () => { bo.classList.toggle('on', b.on); bo.lastChild.textContent = b.on ? 'Полоса ' + (sel + 1) + ' следит за резонансом' : 'Полоса ' + (sel + 1) + ' выключена'; };
    upd(); box.appendChild(row); EK.push({ update: upd });
    const gb = document.createElement('div'); gb.className = 'kgrid';
    ['f', 'q'].forEach(k => { const kn = knob(b.p[k], { size: 56, color: MBC[sel], onInput: () => { sendResBands(); edited('res'); } }); gb.appendChild(kn.el); EK.push(kn); });
    box.appendChild(gb);
    const tip = document.createElement('p'); tip.className = 'note dim';
    tip.textContent = 'Полоса режет только когда её частота громче соседних. Узкая (большой Q) — точечный «звон», широкая — гул и «коробка».';
    box.appendChild(tip);
    const wf = document.createElement('button'); wf.className = 'btn sm'; wf.textContent = 'Найти звон на спектрограмме →';
    wf.title = 'Спектрограмма сама отмечает частоты, которые звенят постоянно. Клик по метке — отдать её сюда';
    wf.onclick = () => { setView('simple'); setSpecMode('wf'); };
    box.appendChild(wf);
    return true;
  }
  box.appendChild(g);
  Object.entries(m.p).forEach(([k, p]) => {
    const ch = () => { sendParam(m.id, k); edited(m.id); if (m.id === 'nr' && k === 'post') rebuildChain(); };
    if (p.choices) { const s = segCtl(p, ch); box.appendChild(s.el); EK.push(s); }
    else { const kn = knob(p, { size: 64, color: m.color, onInput: ch }); g.appendChild(kn.el); EK.push(kn); }
  });
  if (m.id === 'nr') {
    const tip = document.createElement('p'); tip.className = 'note dim';
    tip.textContent = '«ИИ-подавление» — нейросеть подсказывает, где шум, и глубже давит вентилятор и гул. Начало слов не трогает и задержку не добавляет. Работает только при 48 кГц, иначе шумодав остаётся обычным.';
    box.appendChild(tip);
  }
  if (m.id === 'ny') {
    const tip = document.createElement('p'); tip.className = 'note dim';
    tip.textContent = '«Сила сжатия» — как сильно давят копию, «Подмес» — сколько её слышно под голосом, «Улыбка» — подъём низа (120 Гц) и верха (6 кГц) у копии до +6 дБ, «Скорость» — как быстро копия реагирует на слова.';
    box.appendChild(tip);
  }
  return true;
}
function loadModulePreset(m, name) {
  pend.clear();
  setSolo(m.id, null);
  VC.loadPreset(m.id, name).then(ch => {
    applyChain(ch); mpActive[m.id] = name; setDirty(true); if (selMod === m.id) buildParams(); refreshAll(); toast(m.name + ': «' + name + '»');
  }).catch(e => toast(errText(e)));
}
function saveModulePreset(m, name) {
  flush().then(() => VC.savePreset(m.id, name)).then(list => {
    MPL[m.id] = list || MPL[m.id]; mpActive[m.id] = name;
    if (selMod === m.id) { renderParams(); updEditor(); }
    toast(m.name + ': сохранено как «' + name + '»');
  }).catch(e => { toast(errText(e)); if (selMod === m.id) renderParams(); });
}
function updEditor() {
  const m = M[selMod]; if (!$('#edOn')) return;
  $('#edOn').classList.toggle('on', m.on); $('#ed').classList.toggle('off', !m.on);
  $('#edRm').hidden = !inRack(m);
  $('#edLat').textContent = modLat(m) + ' мс задержки';
  EK.forEach(k => k.update());
  $$('.mpc[data-n]').forEach(b => b.classList.toggle('on', m.on && (mpActive[m.id] === b.dataset.n || (!mpActive[m.id] && mpMatch(m, b.dataset.n)))));
}
function refreshAll(skip) { updMacros(skip); updTiles(); updEditor(); updChips(); updLatency(); histMark(); }

// ---------- canvas helpers ----------
const FMIN = 20, FMAX = 20000;
const fx = (f, w) => w * Math.log(f / FMIN) / Math.log(FMAX / FMIN);
const xf = (x, w) => FMIN * (FMAX / FMIN) ** clamp(x / w, 0, 1);
const specY = h => db => clamp((-10 - db) / 90 * h, 0, h);
function fit(cv) { const r = cv.getBoundingClientRect(), d = window.devicePixelRatio || 1, W = Math.max(1, Math.round(r.width * d)), H = Math.max(1, Math.round(r.height * d)); if (cv.width !== W || cv.height !== H) { cv.width = W; cv.height = H; } const c = cv.getContext('2d'); c.setTransform(d, 0, 0, d, 0, 0); c.clearRect(0, 0, r.width, r.height); return [c, r.width, r.height]; }
function hexA(h, a) { const n = parseInt(h.slice(1), 16); return `rgba(${n >> 16},${(n >> 8) & 255},${n & 255},${a})`; }
function line(c, pts, col, lw, dash) { if (!pts.length) return; c.beginPath(); pts.forEach(([x, y], i) => i ? c.lineTo(x, y) : c.moveTo(x, y)); c.strokeStyle = col; c.lineWidth = lw; c.lineJoin = 'round'; c.setLineDash(dash || []); c.stroke(); c.setLineDash([]); }
function tag(c, x, y, t, col, al) { c.font = '500 11px ' + MONO; c.fillStyle = col; c.textAlign = al || 'left'; c.textBaseline = 'middle'; c.fillText(t, x, y); c.textAlign = 'left'; }
function gridF(c, w, h) { c.lineWidth = 1; c.font = '10px ' + MONO; c.textBaseline = 'bottom';
  [[50, '50'], [100, '100'], [200, '200'], [500, '500'], [1000, '1к'], [2000, '2к'], [5000, '5к'], [10000, '10к']].forEach(([f, l]) => { const x = Math.round(fx(f, w)) + 0.5; c.strokeStyle = '#181818'; c.beginPath(); c.moveTo(x, 0); c.lineTo(x, h); c.stroke(); c.fillStyle = '#4a4a4a'; c.fillText(l, x + 4, h - 3); }); }
function gridDb(c, w, vals, map, suf) { c.lineWidth = 1; c.font = '10px ' + MONO; c.textBaseline = 'middle';
  vals.forEach(v => { const y = Math.round(map(v)) + 0.5; c.strokeStyle = v === 0 && suf === ' дБ' ? '#262626' : '#181818'; c.beginPath(); c.moveTo(0, y); c.lineTo(w, y); c.stroke(); c.fillStyle = '#4a4a4a'; c.fillText((v > 0 ? '+' : '') + String(v).replace('-', '−') + (suf || ''), 6, y - 8); }); }
const specPts = (arr, w, map) => Array.from(arr, (v, i) => [fx(FB[i], w), map(v)]);
function fillPts(c, pts, h, fill) { c.beginPath(); pts.forEach(([x, y], i) => i ? c.lineTo(x, y) : c.moveTo(x, y)); c.lineTo(pts[pts.length - 1][0], h); c.lineTo(pts[0][0], h); c.closePath(); c.fillStyle = fill; c.fill(); }
function drawSpectrum(c, w, h, o = {}) {
  const map = specY(h);
  const b = specPts(BEF, w, map); fillPts(c, b, h, 'rgba(255,255,255,' + (o.faint ? 0.03 : 0.06) + ')'); line(c, b, o.faint ? '#2a2a2a' : '#3d3d3d', 1);
  if (live() && !o.noAfter) { const a = specPts(AFT, w, map), gr = c.createLinearGradient(0, 0, 0, h); gr.addColorStop(0, 'rgba(237,237,237,' + (o.faint ? 0.08 : 0.2) + ')'); gr.addColorStop(1, 'rgba(237,237,237,0)'); fillPts(c, a, h, gr); line(c, a, o.faint ? 'rgba(237,237,237,.35)' : '#ededed', o.faint ? 1 : 1.6); }
}
const fin = (v, d) => Number.isFinite(v) ? v : d;

const SH = { tape: x => Math.tanh(x), tube: x => Math.tanh(x + 0.3) - Math.tanh(0.3), hard: x => clamp(x, -1, 1) };

// ---------- on/solo pill next to a node (EQ and multiband) ----------
const PILL_W = 54, PILL_H = 24;
function pillIcon(c, kind, x, y, col) {
  c.strokeStyle = col; c.fillStyle = col; c.lineWidth = 1.6; c.lineCap = 'round';
  if (kind === 'on') {
    c.beginPath(); c.arc(x, y + 1, 5.5, -Math.PI / 2 + 0.75, Math.PI * 1.5 - 0.75); c.stroke();
    c.beginPath(); c.moveTo(x, y - 6); c.lineTo(x, y + 0.5); c.stroke();
  } else {
    c.beginPath(); c.arc(x, y + 1, 5.5, Math.PI, 0); c.stroke();
    c.beginPath(); c.roundRect(x - 7, y + 0.5, 3.4, 6, 1.2); c.roundRect(x + 3.6, y + 0.5, 3.4, 6, 1.2); c.fill();
  }
  c.lineCap = 'butt';
}
function drawPill(c, V, cx, cy, w, idx, on, solo, col) {
  const x = clamp(cx - PILL_W / 2, 4, w - PILL_W - 4), above = cy - 18 - PILL_H >= 4, y = above ? cy - 18 - PILL_H : cy + 18;
  c.beginPath(); c.roundRect(x, y, PILL_W, PILL_H, 7); c.fillStyle = 'rgba(14,14,14,.94)'; c.fill(); c.lineWidth = 1; c.strokeStyle = '#353535'; c.stroke();
  const r1 = [x + 2, y + 2, 24, PILL_H - 4], r2 = [x + 28, y + 2, 24, PILL_H - 4];
  [[r1, 'on', on ? col : '#6b6b6b', false], [r2, 'solo', solo ? '#000' : '#a1a1a1', solo]].forEach(([r, kind, ic, fill]) => {
    if (fill || V.pillHov === kind) { c.beginPath(); c.roundRect(r[0], r[1], r[2], r[3], 5); c.fillStyle = fill ? col : '#262626'; c.fill(); }
    pillIcon(c, kind, r[0] + r[2] / 2, r[1] + r[3] / 2 - 1, ic);
  });
  V.pill = { i: idx, on: r1, solo: r2, above };
}
function pillHit(V, x, y) {
  const p = V.pill; if (!p) return null;
  const inR = r => x >= r[0] && x <= r[0] + r[2] && y >= r[1] && y <= r[1] + r[3];
  return inR(p.on) ? 'on' : inR(p.solo) ? 'solo' : null;
}
// Darken everything outside the soloed region and say what is being listened to.
function soloShade(c, w, h, x1, x2, col, text) {
  x1 = clamp(x1, 0, w); x2 = clamp(x2, 0, w);
  c.fillStyle = 'rgba(0,0,0,.58)'; c.fillRect(0, 0, x1, h); c.fillRect(x2, 0, w - x2, h);
  c.fillStyle = hexA(col, .06); c.fillRect(x1, 0, x2 - x1, h);
  if (x1 > 0.5) line(c, [[x1, 0], [x1, h]], hexA(col, .7), 1, [3, 3]);
  if (x2 < w - 0.5) line(c, [[x2, 0], [x2, h]], hexA(col, .7), 1, [3, 3]);
  if (text) tag(c, w - 10, 14, text, col, 'right');
}
// Frequency range the EQ solo filter lets through: low/high pass for shelves, the bell's -3 dB band otherwise.
function eqSoloRange(b) {
  const f = b.p.f.v;
  if (b.type === 'ls') return [FMIN, f];
  if (b.type === 'hs') return [f, FMAX];
  const k = 1 / (2 * Math.max(0.3, b.p.q.v)), r = Math.sqrt(1 + k * k);
  return [f * (r - k), f * (r + k)];
}
const eqY = h => g => h / 2 - g / 18 * (h * 0.42);
function eqHit(x, y, w, h) {
  const ey = eqY(h); let best = -1, bd = 24;
  M.eq.bands.forEach((b, i) => { const d = Math.hypot(fx(b.p.f.v, w) - x, ey(b.p.g.v) - y); if (d < bd) { bd = d; best = i; } });
  return best;
}

// ---------- multiband geometry ----------
const mbY = h => db => 44 + (-db) / 60 * (h - 70);
const mbYi = (y, h) => -(y - 44) / (h - 70) * 60;
function mbEdges(i) { const n = mbCount(), xo = M.mb.xo; return [i === 0 ? FMIN : xo[i - 1], i === n - 1 ? FMAX : xo[i]]; }
function mbAt(x, w) { const f = xf(x, w), n = mbCount(); for (let i = 0; i < n - 1; i++) if (f < M.mb.xo[i]) return i; return n - 1; }
function mbXoHit(x, w) { const n = mbCount(); let best = -1, bd = 7; for (let k = 0; k < n - 1; k++) { const d = Math.abs(fx(M.mb.xo[k], w) - x); if (d < bd) { bd = d; best = k; } } return best; }
const mbCenter = (i, w) => { const [lo, hi] = mbEdges(i); return (fx(lo, w) + fx(hi, w)) / 2; };

// ---------- breath, leveler, resonance and exciter geometry ----------
const breathY = h => db => 12 + (-db) / 80 * (h - 34);
// The detector compares with the recent speech level; the loudest peak of the visible history stands in for it.
function breathRef() { let mx = -60; S.hist.forEach(p => { if (Number.isFinite(p.i)) mx = Math.max(mx, p.i); }); return mx - 3; }
const breathThr = () => breathRef() - (24 - 14 * M.breath.p.sens.v / 100);
const levY = h => db => 12 + (-db) / 80 * (h - 34);
const levSide = w => w > 560 ? 150 : 0;
const excSide = w => w > 560 ? 190 : 0;
const resY = h => db => 64 + (-db) / 18 * (h * 0.42);
function resHit(x, y, w, h) {
  const ry = resY(h); let best = -1, bd = 16;
  M.res.rb.forEach((b, i) => { const cut = M.res.on && live() && b.on ? Math.min(18, -S.rss[i]) : 0, d = Math.hypot(fx(b.p.f.v, w) - x, ry(-cut) - y); if (d < bd) { bd = d; best = i; } });
  return best;
}
function hpCoef(f, q) { const w = 2 * Math.PI * f / SR, cs = Math.cos(w), al = Math.sin(w) / (2 * q), a0 = 1 + al; return [(1 + cs) / 2 / a0, -(1 + cs) / a0, (1 + cs) / 2 / a0, -2 * cs / a0, (1 - al) / a0]; }
function apCoef(f, q) { const w = 2 * Math.PI * f / SR, cs = Math.cos(w), al = Math.sin(w) / (2 * q), a0 = 1 + al; return [(1 - al) / a0, -2 * cs / a0, 1, -2 * cs / a0, (1 - al) / a0]; }
// Complex response of a biquad at f: [re, im].
function bqC([b0, b1, b2, a1, a2], f) {
  const w = 2 * Math.PI * f / SR, c1 = Math.cos(w), s1 = Math.sin(w), c2 = Math.cos(2 * w), s2 = Math.sin(2 * w);
  const nr = b0 + b1 * c1 + b2 * c2, ni = -(b1 * s1 + b2 * s2), dr = 1 + a1 * c1 + a2 * c2, di = -(a1 * s1 + a2 * s2), d = dr * dr + di * di;
  return [(nr * dr + ni * di) / d, (ni * dr - nr * di) / d];
}
// A single on/off button over a node (resonance bands have no solo).
function drawOnPill(c, V, cx, cy, w, idx, on, col) {
  const W = 28, x = clamp(cx - W / 2, 4, w - W - 4), above = cy - 18 - PILL_H >= 4, y = above ? cy - 18 - PILL_H : cy + 18;
  c.beginPath(); c.roundRect(x, y, W, PILL_H, 7); c.fillStyle = 'rgba(14,14,14,.94)'; c.fill(); c.lineWidth = 1; c.strokeStyle = '#353535'; c.stroke();
  const r = [x + 2, y + 2, W - 4, PILL_H - 4];
  if (V.pillHov === 'on') { c.beginPath(); c.roundRect(r[0], r[1], r[2], r[3], 5); c.fillStyle = '#262626'; c.fill(); }
  pillIcon(c, 'on', r[0] + r[2] / 2, r[1] + r[3] / 2 - 1, on ? col : '#6b6b6b');
  V.pill = { i: idx, on: r, solo: [-1e4, -1e4, 0, 0], above };
}
const VIZ = {
  gate: { hint: 'Тяни зелёную линию — порог. Зелёным отмечено время, когда гейт пропускает голос.', cursor: 'ns-resize',
    draw(c, w, h) { const m = M.gate, map = db => 10 + (-db) / 80 * (h - 30), H = S.hist, st = w / (HN - 1), x0 = w - (H.length - 1) * st;
      gridDb(c, w, [0, -20, -40, -60, -80], map, ' дБ');
      c.fillStyle = hexA(m.color, .08); H.forEach((p, i) => { if (p.go) c.fillRect(x0 + i * st - st / 2, 0, st + 1, h - 20); });
      line(c, H.map((p, i) => [x0 + i * st, map(clamp(fin(p.i, -80), -80, 0))]), '#555', 1.2);
      line(c, H.map((p, i) => [x0 + i * st, map(clamp(fin(p.i, -80) + (m.on ? p.gg : 0), -80, 0))]), '#ededed', 1.5);
      const ty = map(m.p.thr.v); line(c, [[0, ty], [w, ty]], m.on ? m.color : '#555', 1.5, [5, 4]);
      tag(c, w - 8, ty - 10, 'Порог ' + fmt(m.p.thr), m.on ? m.color : '#555', 'right');
      tag(c, 8, h - 8, 'серая — вход   белая — после гейта', '#4a4a4a'); },
    down: () => true, move(x, y, w, h) { M.gate.p.thr.v = clamp(-(y - 10) / (h - 30) * 80, -80, -20); }, keys: ['thr'] },
  nr: { hint: 'Пунктир — шум, который модуль нашёл сам. Закрашено — сколько убрано. Колесо мыши — сила.',
    draw(c, w, h) { const m = M.nr, map = specY(h); gridF(c, w, h); gridDb(c, w, [-20, -40, -60, -80], map, ' дБ'); drawSpectrum(c, w, h, { noAfter: true });
      const red = live() && m.on ? S.gs.nr : 0, nf = specPts(NZF, w, map);
      if (red < -0.1) { const rd = Array.from(NZF, (v, i) => [fx(FB[i], w), map(v + red)]); c.beginPath(); nf.forEach(([x, y], i) => i ? c.lineTo(x, y) : c.moveTo(x, y)); for (let i = rd.length - 1; i >= 0; i--) c.lineTo(rd[i][0], rd[i][1]); c.closePath(); c.fillStyle = hexA(m.color, .16); c.fill(); line(c, rd, hexA(m.color, .5), 1); }
      line(c, nf, m.color, 1.5, [4, 4]);
      if (live()) { const a = specPts(AFT, w, map); line(c, a, '#ededed', 1.6); }
      tag(c, 10, 14, m.on ? 'Шум найден автоматически · убрано ' + Math.abs(red).toFixed(0) + ' дБ' : 'Модуль выключен', m.on ? m.color : '#707070'); },
    wheel(e) { const p = M.nr.p.amt; p.v = clamp(p.v - Math.sign(e.deltaY) * 2, 0, 100); }, wkeys: ['amt'] },
  hpf: { hint: 'Тяни влево-вправо — частота среза. Всё, что левее кривой, убирается.', cursor: 'ew-resize',
    draw(c, w, h) { const m = M.hpf, ry = db => 14 + (-db) / 48 * (h - 40); gridF(c, w, h); drawSpectrum(c, w, h, { faint: true }); gridDb(c, w, [0, -12, -24, -36, -48], ry, ' дБ');
      const pts = []; for (let i = 0; i <= 220; i++) { const f = FMIN * (FMAX / FMIN) ** (i / 220); pts.push([fx(f, w), ry(Math.max(-48, hpfRaw(f)))]); }
      c.beginPath(); pts.forEach(([x, y], i) => i ? c.lineTo(x, y) : c.moveTo(x, y)); c.lineTo(w, ry(0)); c.lineTo(0, ry(0)); c.closePath(); c.fillStyle = hexA(m.color, .12); c.fill();
      line(c, pts, m.on ? m.color : '#555', 2);
      const x = fx(m.p.freq.v, w), y = ry(-3); c.beginPath(); c.arc(x, y, 6, 0, 7); c.fillStyle = m.on ? m.color : '#555'; c.fill();
      tag(c, x + 12, y - 12, fmt(m.p.freq) + ' · ' + m.p.slope.v + ' дБ/окт', m.on ? m.color : '#707070'); },
    down: () => true, move(x, y, w) { M.hpf.p.freq.v = clamp(xf(x, w), 20, 300); }, keys: ['freq'] },
  deess: { hint: 'Фиолетовая полоса — где живут «с» и «ш». Тяни её по частоте.', cursor: 'ew-resize',
    draw(c, w, h) { const m = M.deess, f = m.p.freq.v, hw = 2 ** (m.p.width.v / 2), x1 = fx(f / hw, w), x2 = fx(f * hw, w), gw = w - 28;
      c.fillStyle = hexA(m.color, .1); c.fillRect(x1, 0, x2 - x1, h); gridF(c, w, h); gridDb(c, w, [-20, -40, -60, -80], specY(h), ' дБ'); drawSpectrum(c, w, h);
      line(c, [[fx(f, w), 0], [fx(f, w), h]], hexA(m.color, .7), 1, [3, 3]);
      tag(c, fx(f, w) + 8, 14, 'Шипящие · ' + fmt(m.p.freq), m.on ? m.color : '#707070');
      const gh = (h - 40) * clamp(-(live() && m.on ? S.gs.deess : 0) / 20, 0, 1); c.fillStyle = '#1a1a1a'; c.fillRect(gw + 10, 10, 8, h - 40); c.fillStyle = m.color; c.fillRect(gw + 10, 10, 8, gh); },
    down: () => true, move(x, y, w) { M.deess.p.freq.v = clamp(xf(x, w), 3000, 12000); }, keys: ['freq'] },
  eq: { hint: 'Тяни цветные точки, колесо мыши — ширина. Над точкой: ⏻ — выключить полосу, наушники — слушать только её. Двойной клик — вкл/выкл, Alt + зажать — соло, пока держишь.', cursor: 'default', noJump: true,
    draw(c, w, h) { const m = M.eq, ey = eqY(h); gridF(c, w, h); drawSpectrum(c, w, h, { faint: true }); gridDb(c, w, [12, 6, 0, -6, -12], ey, ' дБ');
      const N = 180, fs = Array.from({ length: N + 1 }, (_, k) => FMIN * (FMAX / FMIN) ** (k / N));
      m.bands.forEach((b, i) => { if (b.on) line(c, fs.map(f => [fx(f, w), ey(bandDb(b, f))]), hexA(EQC[i], i === m.sel ? .7 : .28), 1); });
      const pts = fs.map(f => [fx(f, w), ey(m.bands.reduce((s, b) => s + bandDb(b, f), 0))]);
      c.beginPath(); pts.forEach(([x, y], i) => i ? c.lineTo(x, y) : c.moveTo(x, y)); c.lineTo(w, ey(0)); c.lineTo(0, ey(0)); c.closePath(); c.fillStyle = 'rgba(237,237,237,.06)'; c.fill();
      line(c, pts, m.on ? '#ededed' : '#555', 2);
      if (m.solo !== null) { const sb = m.bands[m.solo], [lo, hi] = eqSoloRange(sb); soloShade(c, w, h, fx(lo, w), fx(hi, w), EQC[m.solo], 'СОЛО · ' + sb.name); }
      m.bands.forEach((b, i) => { const x = fx(b.p.f.v, w), y = ey(b.p.g.v), s = i === m.sel, col = b.on ? EQC[i] : '#5a5a5a', r = s ? 9 : 7;
        if (m.solo === i) { c.beginPath(); c.arc(x, y, r + 5, 0, 7); c.lineWidth = 2; c.strokeStyle = hexA(EQC[i], .55); c.stroke(); }
        c.beginPath(); c.arc(x, y, r, 0, 7); c.fillStyle = s && b.on ? col : '#0a0a0a'; c.fill(); c.lineWidth = 2; c.strokeStyle = col; c.setLineDash(b.on ? [] : [3, 2]); c.stroke(); c.setLineDash([]);
        c.fillStyle = s && b.on ? '#000' : col; c.font = '600 10px ' + MONO; c.textAlign = 'center'; c.textBaseline = 'middle'; c.fillText(i + 1, x, y + 0.5); c.textAlign = 'left'; });
      const pi = m.hov >= 0 ? m.hov : m.sel, pb = m.bands[pi], px = fx(pb.p.f.v, w), py = ey(pb.p.g.v);
      drawPill(c, this, px, py, w, pi, pb.on, m.solo === pi, EQC[pi]);
      const b = m.bands[m.sel], bx = fx(b.p.f.v, w), by = ey(b.p.g.v), pillOnSel = pi === m.sel;
      let ly = pillOnSel ? (this.pill.above ? by + 24 : by + 54) : by < 40 ? by + 24 : by - 22;
      if (ly > h - 18) ly = pillOnSel && this.pill.above ? by - 56 : by - 22;
      const lt = b.name + ' · ' + fmt(b.p.f) + ' · ' + fmt(b.p.g) + (b.on ? '' : ' · выкл');
      c.font = '500 11px ' + MONO; const half = c.measureText(lt).width / 2 + 8;
      tag(c, clamp(bx, half, Math.max(half, w - half)), ly, lt, b.on ? EQC[m.sel] : '#707070', 'center'); },
    hit: (x, y, w, h) => eqHit(x, y, w, h),
    hover(x, y, w, h) { const m = M.eq, p = pillHit(this, x, y); this.pillHov = p; if (p) return 'pointer'; m.hov = eqHit(x, y, w, h); return m.hov >= 0 ? 'grab' : 'default'; },
    down(x, y, w, h) { const m = M.eq, p = pillHit(this, x, y);
      if (p) { const i = this.pill.i; m.sel = i; if (p === 'on') toggleEqBand(i); else { setSolo('eq', m.solo === i ? null : i); renderParams(); } return 'done'; }
      const best = eqHit(x, y, w, h); if (best < 0) return false; if (m.sel !== best) { m.sel = best; renderParams(); }
      const b = m.bands[best]; this.dx = fx(b.p.f.v, w) - x; this.dy = eqY(h)(b.p.g.v) - y; return true; },
    move(x, y, w, h) { const b = M.eq.bands[M.eq.sel]; x += this.dx || 0; y += this.dy || 0; b.p.f.v = clamp(xf(x, w), 20, 20000); b.p.g.v = clamp((h / 2 - y) / (h * 0.42) * 18, -18, 18); },
    dbl(x, y, w, h) { if (pillHit(this, x, y)) return; const i = eqHit(x, y, w, h); if (i >= 0) { M.eq.sel = i; toggleEqBand(i); } },
    wheel(e) { const q = M.eq.bands[M.eq.sel].p.q; q.v = clamp(q.v * (e.deltaY < 0 ? 1.1 : 1 / 1.1), 0.3, 10); } },
  mb: { hint: 'Вертикальные линии — границы полос, тяни их. Тяни полосу вверх-вниз — порог, колесо мыши — степень. Над полосой: ⏻ и соло. Двойной клик — вкл/выкл, Alt + зажать — соло, пока держишь.', cursor: 'ns-resize', noJump: true,
    draw(c, w, h) { const m = M.mb, n = mbCount(), my = mbY(h), act = live() && m.on;
      gridF(c, w, h); drawSpectrum(c, w, h, { faint: true }); gridDb(c, w, [0, -20, -40, -60], my, ' дБ');
      c.font = '500 11px ' + MONO;
      for (let i = 0; i < n; i++) {
        const b = m.mbb[i], [lo, hi] = mbEdges(i), x1 = fx(lo, w), x2 = fx(hi, w), s = i === m.sel, col = b.on ? MBC[i] : '#5a5a5a', cx = (x1 + x2) / 2;
        c.fillStyle = hexA(col, s ? .11 : .05); c.fillRect(x1, 0, x2 - x1, h);
        const ty = my(b.p.thr.v), gr = b.on && act ? Math.min(24, -S.mbs[i]) : 0;
        if (gr > 0.05) { const gh = gr / 24 * (h * 0.35); c.fillStyle = hexA(col, .28); c.fillRect(x1 + 3, ty, x2 - x1 - 6, gh); line(c, [[x1 + 3, ty + gh], [x2 - 3, ty + gh]], hexA(col, .85), 1.2); }
        line(c, [[x1 + 3, ty], [x2 - 3, ty]], m.on ? col : '#555', s ? 2 : 1.4, b.on ? null : [4, 3]);
        c.beginPath(); c.arc(cx, ty, s ? 7 : 5, 0, 7); c.fillStyle = s && b.on ? col : '#0a0a0a'; c.fill(); c.lineWidth = 2; c.strokeStyle = col; c.stroke();
        const nm = mbName(i), wide = x2 - x1 - 8 > c.measureText(nm).width;
        tag(c, cx, 12, wide ? nm : String(i + 1), col, 'center');
        const sub = !b.on ? 'выкл' : m.solo === i ? 'СОЛО' : gr > 0.05 ? '−' + gr.toFixed(1) : fmt(b.p.ratio);
        tag(c, cx, 27, sub, m.solo === i ? col : gr > 0.05 ? col : '#707070', 'center');
      }
      if (m.solo !== null && m.solo < n) {
        const [lo, hi] = mbEdges(m.solo), x1 = fx(lo, w), x2 = fx(hi, w);
        c.fillStyle = 'rgba(0,0,0,.58)'; c.fillRect(0, 0, x1, h); c.fillRect(x2, 0, w - x2, h);
        c.lineWidth = 1.5; c.strokeStyle = hexA(MBC[m.solo], .8); c.strokeRect(x1 + 0.75, 0.75, x2 - x1 - 1.5, h - 1.5);
      }
      for (let k = 0; k < n - 1; k++) {
        const x = Math.round(fx(m.xo[k], w)) + 0.5, hot = this.xoHov === k || (this.drag && this.drag.xo === k);
        line(c, [[x, 36], [x, h - 18]], hot ? '#ededed' : 'rgba(237,237,237,.38)', hot ? 2 : 1);
        c.beginPath(); c.roundRect(x - 4, h - 40, 8, 16, 3); c.fillStyle = hot ? '#ededed' : '#8a8a8a'; c.fill();
        if (hot) tag(c, x + 9, h - 32, fmt({ v: m.xo[k], unit: 'Гц' }), '#ededed');
      }
      const pi = m.hov >= 0 && m.hov < n ? m.hov : Math.min(m.sel, n - 1), pb = m.mbb[pi];
      drawPill(c, this, mbCenter(pi, w), my(pb.p.thr.v), w, pi, pb.on, m.solo === pi, MBC[pi]);
      if (!m.on) tag(c, 10, h - 52, 'Модуль выключен — включи переключателем справа вверху', '#707070'); },
    hit: (x, y, w) => mbAt(x, w),
    hover(x, y, w, h) { const m = M.mb, p = pillHit(this, x, y); this.pillHov = p; if (p) return 'pointer';
      if (x < 0 || x > w || y < 0 || y > h) { m.hov = -1; this.xoHov = -1; return null; }
      this.xoHov = mbXoHit(x, w); m.hov = mbAt(x, w); return this.xoHov >= 0 ? 'ew-resize' : 'ns-resize'; },
    down(x, y, w, h) { const m = M.mb, p = pillHit(this, x, y);
      if (p) { const i = this.pill.i; m.sel = i; if (p === 'on') toggleMbBand(i); else { setSolo('mb', m.solo === i ? null : i); renderParams(); } return 'done'; }
      const k = mbXoHit(x, w); if (k >= 0) { this.drag = { xo: k }; return true; }
      const i = mbAt(x, w); if (m.sel !== i) { m.sel = i; renderParams(); }
      this.drag = { band: i, dy: mbY(h)(m.mbb[i].p.thr.v) - y }; return true; },
    move(x, y, w, h) { const m = M.mb, d = this.drag; if (!d) return;
      if (d.xo !== undefined) {
        const k = d.xo, n = mbCount(), lo = k ? m.xo[k - 1] * 1.25 : 30, hi = k < n - 2 ? m.xo[k + 1] / 1.25 : 16000;
        m.xo[k] = Math.round(clamp(xf(x, w), lo, hi)); this.send = sendMbXo;
      } else { const p = m.mbb[d.band].p.thr; p.v = Math.round(clamp(mbYi(y + d.dy, h), -60, 0) * 10) / 10; this.send = sendMbBands; } },
    up() { const d = this.drag; this.drag = null; if (d && d.xo !== undefined && selMod === 'mb') renderParams(); },
    dbl(x, y, w) { if (pillHit(this, x, y) || mbXoHit(x, w) >= 0) return; const i = mbAt(x, w); M.mb.sel = i; toggleMbBand(i); },
    wheel(e) { const m = M.mb, r = m.mbb[Math.min(m.sel, mbCount() - 1)].p.ratio; r.v = clamp(r.v * (e.deltaY < 0 ? 1.08 : 1 / 1.08), 1, 20); }, wsend: () => sendMbBands() },
  comp: { hint: 'Тяни по графику влево-вправо — порог, колесо мыши — степень. Справа видно, насколько сжимается голос.', cursor: 'ew-resize',
    draw(c, w, h) { const m = M.comp, p = m.p, s = Math.min(h - 28, w * 0.5), x0 = 14, y0 = 12, X = d => x0 + (d + 60) / 60 * s, Y = d => y0 + s - (d + 60) / 60 * s;
      c.lineWidth = 1; c.font = '10px ' + MONO; c.fillStyle = '#4a4a4a';
      for (let d = -60; d <= 0; d += 12) { c.strokeStyle = '#181818'; c.beginPath(); c.moveTo(X(d) + .5, y0); c.lineTo(X(d) + .5, y0 + s); c.moveTo(x0, Y(d) + .5); c.lineTo(x0 + s, Y(d) + .5); c.stroke(); c.textBaseline = 'top'; c.fillText(String(d).replace('-', '−'), X(d) + 3, y0 + s + 3); }
      line(c, [[X(-60), Y(-60)], [X(0), Y(0)]], '#2b2b2b', 1, [4, 4]);
      line(c, [[X(p.thr.v), y0], [X(p.thr.v), y0 + s]], hexA(m.color, .45), 1, [3, 3]);
      const pts = []; for (let d = -60; d <= 0; d += 0.5) pts.push([X(d), Y(clamp(compOut(d, p.thr.v, p.ratio.v, p.knee.v), -60, 0))]);
      line(c, pts, m.on ? m.color : '#555', 2);
      tag(c, X(p.thr.v) + 6, y0 + 10, 'Порог ' + fmt(p.thr) + ' · ' + fmt(p.ratio), m.on ? m.color : '#707070');
      const gr = live() && m.on ? S.gs.comp : 0;
      if (live() && m.on && Number.isFinite(S.inL) && S.inL > -60) {
        // The engine reports gain reduction, not the compressor's input: place the dot on the curve where it gives that reduction.
        let xi = p.thr.v; if (gr < -0.05) { for (let d = -60; d <= 0; d += 0.25) { if (compOut(d, p.thr.v, p.ratio.v, p.knee.v) - d <= gr) { xi = d; break; } xi = d; } } else xi = Math.min(p.thr.v - p.knee.v / 2, clamp(S.inL, -60, 0));
        c.beginPath(); c.arc(X(xi), Y(clamp(compOut(xi, p.thr.v, p.ratio.v, p.knee.v), -60, 0)), 5, 0, 7); c.fillStyle = '#fff'; c.fill();
      }
      const rx = x0 + s + 32, rw = w - rx - 14; if (rw < 60) return;
      tag(c, rx, y0 + 8, 'Сжатие сейчас', '#707070');
      c.font = '600 24px ' + MONO; c.fillStyle = m.on ? m.color : '#555'; c.textBaseline = 'top'; c.fillText(fmt({ v: gr, unit: 'дБ' }), rx, y0 + 20);
      const by = y0 + 62, bh = h - by - 18, bmap = d => by + (-d) / 24 * bh;
      c.font = '10px ' + MONO;
      [0, -6, -12, -18, -24].forEach(d => { const y = Math.round(bmap(d)) + .5; c.strokeStyle = '#181818'; c.beginPath(); c.moveTo(rx, y); c.lineTo(rx + rw, y); c.stroke(); c.fillStyle = '#4a4a4a'; c.textBaseline = 'middle'; c.fillText(String(d).replace('-', '−'), rx + rw - 22, y - 7); });
      const H = S.hist, bst = rw / (HN - 1), bx0 = rx + rw - (H.length - 1) * bst; let sm = 0;
      const gp = H.map((q, i) => { sm += ((m.on ? q.c : 0) - sm) * 0.35; return [bx0 + i * bst, bmap(clamp(sm, -24, 0))]; });
      if (gp.length > 1) { c.beginPath(); c.moveTo(gp[0][0], by); gp.forEach(([x, y]) => c.lineTo(x, y)); c.lineTo(gp[gp.length - 1][0], by); c.closePath(); c.fillStyle = hexA(m.color, .22); c.fill(); line(c, gp, m.color, 1.5); } },
    down(x, y, w, h) { return x < 14 + Math.min(h - 28, w * 0.5) + 10; }, move(x, y, w, h) { const s = Math.min(h - 28, w * 0.5); M.comp.p.thr.v = clamp(-60 + (x - 14) / s * 60, -50, 0); }, keys: ['thr'],
    wheel(e) { const r = M.comp.p.ratio; r.v = clamp(r.v * (e.deltaY < 0 ? 1.08 : 1 / 1.08), 1, 20); }, wkeys: ['ratio'] },
  sat: { hint: 'Кривая показывает, как звук «скругляется». Справа — какие гармоники добавляются. Колесо мыши — драйв.',
    draw(c, w, h) { const m = M.sat, p = m.p, s = Math.min(h - 28, w * 0.5), x0 = 14, y0 = 12, X = v => x0 + (v + 1) / 2 * s, Y = v => y0 + s - (v + 1) / 2 * s;
      c.lineWidth = 1; [-1, -0.5, 0, 0.5, 1].forEach(v => { c.strokeStyle = '#181818'; c.beginPath(); c.moveTo(X(v) + .5, y0); c.lineTo(X(v) + .5, y0 + s); c.moveTo(x0, Y(v) + .5); c.lineTo(x0 + s, Y(v) + .5); c.stroke(); });
      line(c, [[X(-1), Y(-1)], [X(1), Y(1)]], '#2b2b2b', 1, [4, 4]);
      const gd = 1 + p.drive.v / 100 * 6, sh = SH[p.mode.v] || SH.tape, nm = Math.max(Math.abs(sh(gd)), Math.abs(sh(-gd))), mx = p.mix.v / 100, pts = [];
      for (let i = 0; i <= 200; i++) { const x = -1 + i / 100; pts.push([X(x), Y(clamp((1 - mx) * x + mx * sh(x * gd) / nm, -1, 1))]); }
      line(c, pts, m.on ? m.color : '#555', 2);
      tag(c, x0 + 6, y0 + 10, fmt(p.mode) + ' · драйв ' + fmt(p.drive), m.on ? m.color : '#707070');
      const rx = x0 + s + 32, rw = w - rx - 14; if (rw < 80) return;
      tag(c, rx, y0 + 8, 'Добавленные гармоники', '#707070');
      const amt = m.on ? p.drive.v / 100 * mx : 0, bh = h - y0 - 70, bw = rw / 8;
      for (let n = 2; n <= 9; n++) { const odd = n % 2 === 1;
        const hv = p.mode.v === 'tape' ? (odd ? 0.9 / (n - 1) : 0.1 / n) : p.mode.v === 'tube' ? (odd ? 0.35 / n : 0.95 / (n - 1)) : (odd ? 0.9 / Math.sqrt(n) : 0.03);
        const bhh = bh * clamp(hv * amt * 1.6, 0, 1), bx = rx + (n - 2) * bw + 4;
        c.fillStyle = '#161616'; c.fillRect(bx, y0 + 34, bw - 8, bh); c.fillStyle = hexA(m.color, odd ? .85 : .55); c.fillRect(bx, y0 + 34 + bh - bhh, bw - 8, bhh);
        c.fillStyle = '#4a4a4a'; c.font = '10px ' + MONO; c.textBaseline = 'top'; c.textAlign = 'center'; c.fillText(n + '×', bx + (bw - 8) / 2, y0 + 40 + bh); c.textAlign = 'left'; } },
    wheel(e) { const p = M.sat.p.drive; p.v = clamp(p.v - Math.sign(e.deltaY) * 2, 0, 100); }, wkeys: ['drive'] },
  lim: { hint: 'Белая линия — уровень на выходе, красное — где лимитер срезал пики. Тяни пунктир — потолок.', cursor: 'ns-resize',
    draw(c, w, h) { const m = M.lim, map = db => 12 + (-db) / 36 * (h - 30), H = S.hist, st = w / (HN - 1), x0 = w - (H.length - 1) * st;
      gridDb(c, w, [0, -6, -12, -18, -24, -30], map, ' дБ');
      c.fillStyle = hexA(m.color, .55); H.forEach((q, i) => { if (m.on && q.l < -0.05) c.fillRect(x0 + i * st, map(0), Math.max(1, st), Math.min(36, -q.l) / 36 * (h - 30)); });
      const pts = []; H.forEach((q, i) => { if (Number.isFinite(q.o)) pts.push([x0 + i * st, map(clamp(q.o, -36, 0))]); });
      line(c, pts, '#ededed', 1.4);
      const cy = map(m.p.ceil.v); line(c, [[0, cy], [w, cy]], m.on ? m.color : '#555', 1.5, [5, 4]);
      tag(c, w - 8, cy - 10, 'Потолок ' + fmt(m.p.ceil), m.on ? m.color : '#707070', 'right');
      if (!pts.length) tag(c, 10, h - 10, 'оба выхода выключены — уровень не виден', '#4a4a4a'); },
    down: () => true, move(x, y, w, h) { M.lim.p.ceil.v = clamp(-(y - 12) / (h - 30) * 36, -12, 0); }, keys: ['ceil'] },
  breath: { hint: 'Цветом отмечены найденные вдохи. Пунктир — граница: всё тише неё и похожее на шум считается вдохом. Тяни пунктир вверх-вниз — чувствительность, колесо мыши — насколько тише.', cursor: 'ns-resize',
    draw(c, w, h) { const m = M.breath, map = breathY(h), H = S.hist, st = w / (HN - 1), x0 = w - (H.length - 1) * st, on = m.on && live();
      gridDb(c, w, [0, -20, -40, -60, -80], map, ' дБ');
      let count = 0, prev = false; c.fillStyle = hexA(m.color, .16);
      H.forEach((p, i) => { const b = on && p.b < -0.5; if (b) c.fillRect(x0 + i * st - st / 2, 0, st + 1, h - 22); if (b && !prev) count++; prev = b; });
      line(c, H.map((p, i) => [x0 + i * st, map(clamp(fin(p.i, -80), -80, 0))]), '#555', 1.2);
      line(c, H.map((p, i) => [x0 + i * st, map(clamp(fin(p.i, -80) + (on ? fin(p.b, 0) : 0), -80, 0))]), '#ededed', 1.5);
      const ty = map(clamp(breathThr(), -80, 0)); line(c, [[0, ty], [w, ty]], m.on ? m.color : '#555', 1.5, [5, 4]);
      tag(c, w - 8, ty - 10, 'Граница вдоха · чувствительность ' + fmt(m.p.sens), m.on ? m.color : '#707070', 'right');
      const now = on && S.gs.breath < -0.5;
      tag(c, 10, 14, !m.on ? 'Модуль выключен' : now ? 'Вдох — тише на ' + Math.abs(S.gs.breath).toFixed(1) + ' дБ' : 'Вдохов за 8 с: ' + count + ' · тише на ' + fmt(m.p.amt).replace('−', ''), now ? m.color : '#a1a1a1');
      tag(c, 8, h - 8, 'серая — вход   белая — после   цветом — вдохи', '#4a4a4a'); },
    down: () => true,
    move(x, y, w, h) { const db = -(y - 12) / (h - 34) * 80, gap = breathRef() - db; M.breath.p.sens.v = Math.round(clamp((24 - gap) / 14 * 100, 0, 100)); }, keys: ['sens'],
    wheel(e) { const p = M.breath.p.amt; p.v = clamp(p.v - Math.sign(e.deltaY) * 2, 0, 100); }, wkeys: ['amt'] },
  lev: { hint: 'Серая — уровень голоса, белая — после выравнивания. Тяни линию цели вверх-вниз; нижний пунктир — порог паузы, тише него громкость не трогается. Колесо мыши — запас.', cursor: 'ns-resize',
    draw(c, w, h) { const m = M.lev, p = m.p, on = m.on && live(), rw = levSide(w), gw = w - rw, map = levY(h), H = S.hist, st = gw / (HN - 1), x0 = gw - (H.length - 1) * st;
      gridDb(c, gw, [0, -10, -20, -30, -40, -50, -60, -70], map, ' дБ');
      const fy = map(p.floor.v); c.fillStyle = 'rgba(255,255,255,.03)'; c.fillRect(0, fy, gw, Math.max(0, h - 22 - fy));
      line(c, [[0, fy], [gw, fy]], this.drag === 'floor' ? '#a1a1a1' : '#5a5a5a', 1, [2, 4]);
      tag(c, gw - 8, fy + 11, 'Пауза тише ' + fmt(p.floor) + ' — громкость замирает', '#5a5a5a', 'right');
      const ty = map(p.target.v); c.fillStyle = hexA(m.color, .07); c.fillRect(0, map(p.target.v + 3), gw, map(p.target.v - 3) - map(p.target.v + 3));
      const r = q => clamp(fin(q.r, -80), -80, 0);
      line(c, H.map((q, i) => [x0 + i * st, map(r(q))]), '#555', 1.2);
      line(c, H.map((q, i) => [x0 + i * st, map(clamp(r(q) + (on ? fin(q.lv, 0) : 0), -80, 0))]), '#ededed', 1.5);
      line(c, [[0, ty], [gw, ty]], m.on ? m.color : '#555', 1.5, [5, 4]);
      tag(c, gw - 8, ty - 10, 'Цель ' + fmt(p.target), m.on ? m.color : '#707070', 'right');
      tag(c, 8, h - 8, 'серая — вход   белая — после автогромкости', '#4a4a4a');
      if (!rw) return;
      const rx = gw + 26, g = on ? S.gs.lev : 0, rg = Math.max(1, p.range.v), frozen = on && fin(S.m && S.m.inputRmsDb, -120) < p.floor.v;
      tag(c, rx, 18, 'Сейчас', '#707070');
      c.font = '600 24px ' + MONO; c.fillStyle = m.on ? m.color : '#555'; c.textBaseline = 'top'; c.fillText(Math.abs(g) < 0.05 ? '0.0 дБ' : fmtDb(g), rx, 30);
      tag(c, rx, 70, !m.on ? 'выключена' : frozen ? 'пауза — замерла' : g > 0.3 ? 'поднимает голос' : g < -0.3 ? 'убавляет голос' : 'голос на цели', '#a1a1a1');
      const by = 92, bh = h - by - 24, mid = by + bh / 2, bx = rx + 8, bw = 14, gy = v => mid - clamp(v / rg, -1, 1) * bh / 2;
      c.fillStyle = '#161616'; c.fillRect(bx, by, bw, bh);
      c.fillStyle = hexA(m.color, .75); const y1 = gy(g); c.fillRect(bx, Math.min(mid, y1), bw, Math.abs(y1 - mid));
      line(c, [[bx - 4, mid], [bx + bw + 4, mid]], '#707070', 1);
      c.font = '10px ' + MONO; c.fillStyle = '#4a4a4a'; c.textBaseline = 'middle';
      c.fillText('+' + rg.toFixed(0), bx + bw + 8, by + 5); c.fillText('0', bx + bw + 8, mid); c.fillText('−' + rg.toFixed(0), bx + bw + 8, by + bh - 5); },
    down(x, y, w, h) { if (x > w - levSide(w)) return false; const map = levY(h), p = M.lev.p;
      this.drag = Math.abs(y - map(p.floor.v)) < Math.abs(y - map(p.target.v)) ? 'floor' : 'target'; return true; },
    move(x, y, w, h) { const db = -(y - 12) / (h - 34) * 80, p = M.lev.p;
      if (this.drag === 'floor') p.floor.v = Math.round(clamp(db, -70, -30)); else p.target.v = Math.round(clamp(db, -30, -10) * 2) / 2; },
    up() { this.drag = null; }, keys: ['target', 'floor'],
    wheel(e) { const p = M.lev.p.range; p.v = clamp(Math.round((p.v - Math.sign(e.deltaY) * 0.5) * 2) / 2, 0, 18); }, wkeys: ['range'] },
  res: { hint: 'Точки — частоты, где голос может гудеть или «звенеть». Тяни точку по частоте, колесо мыши — ширина. Над точкой ⏻ — включить или выключить, двойной клик — то же. Заливка — сколько срезано прямо сейчас.', cursor: 'default', noJump: true,
    draw(c, w, h) { const m = M.res, on = m.on && live(), ry = resY(h), N = 200, depth = Math.max(0.1, m.p.depth.v);
      gridF(c, w, h); drawSpectrum(c, w, h, { faint: true }); gridDb(c, w, [0, -6, -12, -18], ry, ' дБ');
      const fs = Array.from({ length: N + 1 }, (_, k) => FMIN * (FMAX / FMIN) ** (k / N)).filter(f => f < SR * 0.5);
      const cuts = m.rb.map((b, i) => on && b.on ? Math.min(18, -S.rss[i]) : 0);
      m.rb.forEach((b, i) => { if (!b.on) return; const cf = coef('pk', Math.min(b.p.f.v, SR * 0.45), -depth, b.p.q.v);
        line(c, fs.map(f => [fx(f, w), ry(magDb(cf, f))]), hexA(MBC[i], i === m.sel ? .6 : .28), 1, [3, 3]); });
      const now = m.rb.map((b, i) => cuts[i] > 0.05 ? coef('pk', Math.min(b.p.f.v, SR * 0.45), -cuts[i], b.p.q.v) : null);
      const pts = fs.map(f => [fx(f, w), ry(now.reduce((s, cf) => s + (cf ? magDb(cf, f) : 0), 0))]);
      c.beginPath(); pts.forEach(([x, y], i) => i ? c.lineTo(x, y) : c.moveTo(x, y)); c.lineTo(w, ry(0)); c.lineTo(0, ry(0)); c.closePath(); c.fillStyle = hexA(m.color, .22); c.fill();
      line(c, pts, m.on ? m.color : '#555', 2);
      m.rb.forEach((b, i) => { const x = fx(b.p.f.v, w), y = ry(-cuts[i]), s = i === m.sel, col = b.on ? MBC[i] : '#5a5a5a', r = s ? 9 : 7;
        c.beginPath(); c.arc(x, y, r, 0, 7); c.fillStyle = s && b.on ? col : '#0a0a0a'; c.fill(); c.lineWidth = 2; c.strokeStyle = col; c.setLineDash(b.on ? [] : [3, 2]); c.stroke(); c.setLineDash([]);
        c.fillStyle = s && b.on ? '#000' : col; c.font = '600 10px ' + MONO; c.textAlign = 'center'; c.textBaseline = 'middle'; c.fillText(i + 1, x, y + 0.5); c.textAlign = 'left';
        if (cuts[i] > 0.3) tag(c, x, y + r + 10, '−' + cuts[i].toFixed(1), col, 'center'); });
      const pi = m.hov >= 0 ? m.hov : m.sel, pb = m.rb[pi];
      drawOnPill(c, this, fx(pb.p.f.v, w), ry(-cuts[pi]), w, pi, pb.on, MBC[pi]);
      const b = m.rb[m.sel];
      tag(c, 10, 14, !m.on ? 'Модуль выключен' : !resOnCount() ? 'Все полосы выключены — включи нужные ⏻ над точкой или выбери пресет' : 'Полоса ' + (m.sel + 1) + ' · ' + fmt(b.p.f) + ' · Q ' + fmt(b.p.q) + (b.on ? '' : ' · выкл'), !m.on || !resOnCount() ? '#707070' : MBC[m.sel]); },
    hover(x, y, w, h) { const m = M.res, p = pillHit(this, x, y); this.pillHov = p; if (p) return 'pointer'; m.hov = resHit(x, y, w, h); return m.hov >= 0 ? 'ew-resize' : 'default'; },
    down(x, y, w, h) { const m = M.res, p = pillHit(this, x, y);
      if (p) { toggleResBand(this.pill.i); return 'done'; }
      const i = resHit(x, y, w, h); if (i < 0) return false; if (m.sel !== i) { m.sel = i; renderParams(); }
      this.dx = fx(m.rb[i].p.f.v, w) - x; return true; },
    move(x, y, w) { const b = M.res.rb[M.res.sel]; b.p.f.v = Math.round(clamp(xf(x + (this.dx || 0), w), 40, 18000)); },
    send: () => sendResBands(),
    dbl(x, y, w, h) { if (pillHit(this, x, y)) return; const i = resHit(x, y, w, h); if (i >= 0) toggleResBand(i); },
    wheel(e) { const m = M.res; if (m.hov >= 0 && m.hov !== m.sel) { m.sel = m.hov; renderParams(); } const q = m.rb[m.sel].p.q; q.v = clamp(q.v * (e.deltaY < 0 ? 1.1 : 1 / 1.1), 1, 20); }, wsend: () => sendResBands() },
  exc: { hint: 'Белая кривая — каким станет верх, пунктир — добавленная часть: она начинается от частоты среза. Тяни по графику влево-вправо — частота, колесо мыши — драйв. Справа — какие обертона добавляются.', cursor: 'ew-resize',
    draw(c, w, h) { const m = M.exc, p = m.p, rw = excSide(w), gw = w - rw, ry = db => 20 + (9 - db) / 33 * (h - 46);
      gridF(c, gw, h); drawSpectrum(c, gw, h, { faint: true }); gridDb(c, gw, [6, 0, -6, -12, -18, -24], ry, ' дБ');
      // The voice runs through the allpass that matches the added part's two high-passes, so they add up in phase.
      const fc = Math.min(p.freq.v, SR * 0.4), hc = hpCoef(fc, Math.SQRT1_2), ac = apCoef(fc, Math.SQRT1_2), a = (m.on ? p.mix.v / 100 : 0) * (p.mode.v === 'tube' ? 1 - Math.tanh(0.3) ** 2 : 1);
      const add = [], tot = [];
      for (let k = 0; k <= 220; k++) { const f = FMIN * (FMAX / FMIN) ** (k / 220); if (f >= SR * 0.5) break;
        const [r1, i1] = bqC(hc, f), [ar, ai] = bqC(ac, f), re = r1 * r1 - i1 * i1, im = 2 * r1 * i1, x = fx(f, gw);
        add.push([x, ry(clamp(20 * Math.log10(Math.max(1e-6, a * Math.hypot(re, im))), -40, 12))]);
        tot.push([x, ry(20 * Math.log10(Math.hypot(ar + a * re, ai + a * im)))]); }
      if (a > 0) { fillPts(c, add, h - 20, hexA(m.color, .1)); line(c, add, hexA(m.color, .7), 1.2, [4, 3]); }
      line(c, tot, m.on ? '#ededed' : '#555', 2);
      const x = fx(fc, gw); line(c, [[x, 0], [x, h - 20]], hexA(m.color, .6), 1, [3, 3]);
      c.beginPath(); c.arc(x, ry(0), 6, 0, 7); c.fillStyle = m.on ? m.color : '#555'; c.fill();
      tag(c, x + 10, ry(0) - 14, 'от ' + fmt(p.freq), m.on ? m.color : '#707070');
      tag(c, 10, 14, m.on ? fmt(p.mode) + ' · драйв ' + fmt(p.drive) + ' · количество ' + fmt(p.mix) : 'Модуль выключен', m.on ? m.color : '#707070');
      if (!rw) return;
      const rx = gw + 26, bw = (rw - 40) / 6, bh = h - 96, amt = m.on ? p.drive.v / 100 * p.mix.v / 100 : 0;
      tag(c, rx, 18, 'Добавленные обертона', '#707070');
      for (let n = 2; n <= 7; n++) { const odd = n % 2 === 1;
        const hv = p.mode.v === 'tube' ? (odd ? 0.3 / n : 0.95 / (n - 1)) : (odd ? 0.9 / (n - 1) : 0.08 / n);
        const bhh = bh * clamp(hv * amt * 2.4, 0, 1), bx = rx + (n - 2) * bw;
        c.fillStyle = '#161616'; c.fillRect(bx, 40, bw - 6, bh); c.fillStyle = hexA(m.color, odd ? .85 : .55); c.fillRect(bx, 40 + bh - bhh, bw - 6, bhh);
        c.fillStyle = '#4a4a4a'; c.font = '10px ' + MONO; c.textBaseline = 'top'; c.textAlign = 'center'; c.fillText(n + '×', bx + (bw - 6) / 2, 46 + bh); c.textAlign = 'left'; } },
    down(x, y, w) { return x < w - excSide(w); }, move(x, y, w) { M.exc.p.freq.v = Math.round(clamp(xf(x, w - excSide(w)), 1500, 12000)); }, keys: ['freq'],
    wheel(e) { const p = M.exc.p.drive; p.v = clamp(p.v - Math.sign(e.deltaY) * 2, 0, 100); }, wkeys: ['drive'] },
  mic: { hint: 'Белая кривая — какую поправку модуль вносит в звук. Пунктиры — из чего она сложена: микрофон, комната и близость. Кривые примерные. Колесо мыши — сила.',
    draw(c, w, h) { const m = M.mic, p = m.p, ry = db => h / 2 - db / 9 * (h * 0.4), s = p.strength.v / 100;
      gridF(c, w, h); drawSpectrum(c, w, h, { faint: true }); gridDb(c, w, [6, 3, 0, -3, -6], ry, ' дБ');
      const mk = list => list.map(([t, f0, g, q]) => coef(t, Math.min(f0, SR * 0.45), g * s, q));
      const parts = [
        { cf: mk((MIC_MODELS[p.model.v] || MIC_MODELS.none).f), col: m.color, name: 'микрофон' },
        { cf: mk((MIC_ROOMS[p.room.v] || MIC_ROOMS.neutral).f), col: '#34d399', name: 'комната' },
        { cf: p.proximity.v > 0.5 ? [coef('ls', 180, -5 * p.proximity.v / 100, 0.6)] : [], col: '#facc15', name: 'близость' },
      ];
      const fs = []; for (let k = 0; k <= 200; k++) { const f = FMIN * (FMAX / FMIN) ** (k / 200); if (f < SR * 0.5) fs.push(f); }
      const sum = (cfs, f) => cfs.reduce((a, cf) => a + magDb(cf, f), 0);
      parts.forEach(pt => { if (pt.cf.length) line(c, fs.map(f => [fx(f, w), ry(clamp(sum(pt.cf, f), -9, 9))]), hexA(pt.col, m.on ? .75 : .3), 1.2, [4, 3]); });
      const tot = fs.map(f => [fx(f, w), ry(clamp(parts.reduce((a, pt) => a + sum(pt.cf, f), 0), -9, 9))]);
      c.beginPath(); tot.forEach(([x, y], i) => i ? c.lineTo(x, y) : c.moveTo(x, y)); c.lineTo(tot[tot.length - 1][0], ry(0)); c.lineTo(0, ry(0)); c.closePath(); c.fillStyle = hexA(m.color, .1); c.fill();
      line(c, tot, m.on ? '#ededed' : '#555', 2);
      tag(c, 10, 14, m.on ? (MIC_MODELS[p.model.v] || MIC_MODELS.none).short + ' · комната: ' + (MIC_ROOMS[p.room.v] || MIC_ROOMS.neutral).short.toLowerCase() + ' · сила ' + fmt(p.strength) : 'Модуль выключен', m.on ? m.color : '#707070');
      c.font = '500 11px ' + MONO; let lx = 10;
      parts.forEach(pt => { const on = pt.cf.length > 0; line(c, [[lx, 34], [lx + 14, 34]], on ? pt.col : '#3d3d3d', 1.4, [4, 3]); tag(c, lx + 19, 34, pt.name, on ? '#a1a1a1' : '#4a4a4a'); lx += 26 + c.measureText(pt.name).width + 14; });
      if (!micActive()) tag(c, w / 2, ry(0) - 16, 'Выбери микрофон или комнату справа', '#707070', 'center'); },
    wheel(e) { const p = M.mic.p.strength; p.v = clamp(p.v - Math.sign(e.deltaY) * 2, 0, 100); }, wkeys: ['strength'] },
  ny: { hint: 'Слева — насколько сжата копия сейчас и за последние секунды. Справа — сколько копии подмешано под чистый голос и её «улыбка». Колесо мыши — подмес.',
    draw(c, w, h) { const m = M.ny, p = m.p, on = m.on && live(), rw = w > 600 ? Math.min(320, Math.round(w * 0.42)) : 0, gw = w - rw, gr = on ? S.gs.ny : 0;
      tag(c, 14, 18, 'Копия сжата сейчас', '#707070');
      c.font = '600 24px ' + MONO; c.fillStyle = m.on ? m.color : '#555'; c.textBaseline = 'top'; c.fillText(fmt({ v: gr, unit: 'дБ' }), 14, 30);
      tag(c, 14, 70, !m.on ? 'модуль выключен' : Math.abs(gr) < 0.3 ? 'пауза — копия отдыхает' : 'чистый голос не тронут, копия добавляет плотность', '#a1a1a1');
      const by = rw ? 96 : 140, bh = h - by - 24, gx = 14, gww = gw - 28, bmap = d => by + (-d) / 30 * bh;
      if (!rw) {
        // Narrow editor: the dry + copy blend as two short bars instead of the side panel.
        const lx = gx + 52, lw = Math.max(40, Math.min(200, gww - 150));
        [['Голос', 1, 'rgba(237,237,237,' + (m.on ? .8 : .3) + ')', '100 %'], ['Копия', p.blend.v / 100, hexA(m.color, m.on ? .85 : .3), fmt(p.blend) + ' · улыбка +' + (p.tone.v / 100 * 6).toFixed(1) + ' дБ']].forEach(([n, k, col, v], i) => {
          const y = 92 + i * 18; tag(c, gx, y + 4, n, '#a1a1a1');
          c.fillStyle = '#161616'; c.fillRect(lx, y, lw, 8); c.fillStyle = col; c.fillRect(lx, y, lw * k, 8);
          tag(c, lx + lw + 8, y + 4, v, '#707070');
        });
      }
      c.font = '10px ' + MONO;
      [0, -6, -12, -18, -24, -30].forEach(d => { const y = Math.round(bmap(d)) + .5; c.strokeStyle = '#181818'; c.lineWidth = 1; c.beginPath(); c.moveTo(gx, y); c.lineTo(gx + gww, y); c.stroke(); c.fillStyle = '#4a4a4a'; c.textBaseline = 'middle'; c.fillText(String(d).replace('-', '−'), gx + gww - 22, y - 7); });
      const H = S.hist, st = gww / (HN - 1), x0 = gx + gww - (H.length - 1) * st; let sm = 0;
      const gp = H.map((q, i) => { sm += ((m.on ? fin(q.ny, 0) : 0) - sm) * 0.35; return [x0 + i * st, bmap(clamp(sm, -30, 0))]; });
      if (gp.length > 1) { c.beginPath(); c.moveTo(gp[0][0], by); gp.forEach(([x, y]) => c.lineTo(x, y)); c.lineTo(gp[gp.length - 1][0], by); c.closePath(); c.fillStyle = hexA(m.color, .22); c.fill(); line(c, gp, m.on ? m.color : '#555', 1.5); }
      tag(c, gx, h - 8, 'сжатие копии за последние 8 с', '#4a4a4a');
      if (!rw) return;
      const rx = gw + 18, top = 44, bh2 = Math.round(clamp(h * 0.32, 60, 160)), bw = 38, dry = rx + 6, cp = rx + 6 + bw + 44;
      line(c, [[gw, 10], [gw, h - 10]], '#1f1f1f', 1);
      tag(c, rx, 18, 'Что уходит на выход', '#707070');
      c.fillStyle = '#161616'; c.fillRect(dry, top, bw, bh2); c.fillRect(cp, top, bw, bh2);
      c.fillStyle = 'rgba(237,237,237,' + (m.on ? .8 : .3) + ')'; c.fillRect(dry, top, bw, bh2);
      const ch = bh2 * p.blend.v / 100; c.fillStyle = hexA(m.color, m.on ? .85 : .3); c.fillRect(cp, top + bh2 - ch, bw, ch);
      // Hatching on the copy: it is squashed, so its peaks are flat.
      c.strokeStyle = 'rgba(0,0,0,.35)'; c.lineWidth = 2; c.beginPath(); for (let y = top + bh2 - ch + 5; y < top + bh2; y += 7) { c.moveTo(cp, y); c.lineTo(cp + bw, y); } c.stroke();
      c.font = '600 18px ' + MONO; c.fillStyle = '#707070'; c.textAlign = 'center'; c.textBaseline = 'middle'; c.fillText('+', (dry + bw + cp) / 2, top + bh2 / 2); c.textAlign = 'left';
      tag(c, dry + bw / 2, top + bh2 + 14, 'Голос', '#a1a1a1', 'center'); tag(c, dry + bw / 2, top + bh2 + 28, '100 %', '#4a4a4a', 'center');
      tag(c, cp + bw / 2, top + bh2 + 14, 'Копия', m.on ? m.color : '#707070', 'center'); tag(c, cp + bw / 2, top + bh2 + 28, fmt(p.blend), '#4a4a4a', 'center');
      const sx = rx, sw = rw - 36, sy = top + bh2 + 66, sh = Math.min(160, h - sy - 20); if (sh < 50) return;
      const g = p.tone.v / 100 * 6, sp = sh / 2 + sy, smy = db => sp - db / 7 * (sh / 2), lsC = coef('ls', 120, g, 0.7), hsC = coef('hs', Math.min(6000, SR * 0.45), g, 0.7), pts = [];
      for (let k = 0; k <= 80; k++) { const f = FMIN * (FMAX / FMIN) ** (k / 80); if (f >= SR * 0.5) break; pts.push([sx + fx(f, sw), smy(magDb(lsC, f) + magDb(hsC, f))]); }
      tag(c, sx, sy - 10, 'Улыбка копии · +' + g.toFixed(1) + ' дБ', '#707070');
      line(c, [[sx, smy(0)], [sx + sw, smy(0)]], '#262626', 1);
      [120, 6000].forEach(f => { const x = Math.round(sx + fx(f, sw)) + .5; line(c, [[x, sy], [x, sy + sh]], '#1f1f1f', 1); tag(c, x + 3, sy + sh - 4, f >= 1000 ? f / 1000 + 'к' : String(f), '#4a4a4a'); });
      line(c, pts, m.on ? m.color : '#555', 1.8); },
    wheel(e) { const p = M.ny.p.blend; p.v = clamp(p.v - Math.sign(e.deltaY) * 2, 0, 100); }, wkeys: ['blend'] },
};
function vizSend(m, keys, send) {
  if (send) send();
  else if (m.id === 'eq') sendBand(m.sel);
  else (keys || []).forEach(k => sendParam(m.id, k));
  edited(m.id);
}
function bindViz(cv, m) {
  const V = VIZ[m.id]; cv.style.cursor = V.cursor || 'default'; V.pill = null; V.pillHov = null; V.drag = null;
  if (m.hov !== undefined) m.hov = -1;
  const pos = e => { const r = cv.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top, r.width, r.height]; };
  let busy = false;
  const hold = (e, done) => {
    busy = true; cv.setPointerCapture(e.pointerId);
    const up = () => { busy = false; cv.removeEventListener('pointerup', up); cv.removeEventListener('pointercancel', up); done(); };
    cv.addEventListener('pointerup', up); cv.addEventListener('pointercancel', up);
  };
  cv.onpointerdown = e => {
    if (e.button !== 0) return;
    const [x, y, w, h] = pos(e);
    // Alt + hold on a band: hear it alone while the button is down, then go back to what was soloed before.
    if (e.altKey && V.hit) {
      const i = V.hit(x, y, w, h); if (i < 0) return;
      e.preventDefault(); const prev = m.solo;
      setSolo(m.id, i); hold(e, () => setSolo(m.id, prev));
      return;
    }
    if (!V.down) return;
    const res = V.down(x, y, w, h, e); if (!res || res === 'done') return;
    const mv = ev => { const [a, b, ww, hh] = pos(ev); V.move(a, b, ww, hh); vizSend(m, V.keys, V.send); };
    if (!V.noJump) mv(e);
    cv.addEventListener('pointermove', mv);
    hold(e, () => { cv.removeEventListener('pointermove', mv); V.up && V.up(); });
  };
  if (V.hover) {
    cv.onpointermove = e => { if (busy) return; const [x, y, w, h] = pos(e); cv.style.cursor = V.hover(x, y, w, h) || V.cursor || 'default'; };
    cv.onpointerleave = () => { if (!busy) V.hover(-1e4, -1e4, 1, 1); };
  }
  if (V.dbl) cv.ondblclick = e => { const [x, y, w, h] = pos(e); V.dbl(x, y, w, h); };
  if (V.wheel) cv.addEventListener('wheel', e => { e.preventDefault(); V.wheel(e); vizSend(m, V.wkeys, V.wsend); }, { passive: false });
}

function drawMain() {
  const [c, w, h] = fit($('#specCv')), map = specY(h);
  gridF(c, w, h); gridDb(c, w, [-20, -40, -60, -80], map, ' дБ'); drawSpectrum(c, w, h);
  const talk = Number.isFinite(S.inL) && S.inL > M.gate.p.thr.v + 6;
  const gated = M.gate.on && live() && S.gs.gate < -3;
  if (S.m) tag(c, w - 10, 14, talk ? 'голос' : gated ? 'пауза · гейт заглушил фон' : 'пауза', talk ? '#a1a1a1' : gated ? '#22c55e' : '#707070', 'right');
  else tag(c, w - 10, 14, 'нет сигнала', '#707070', 'right');
  updBypBadge();
}
function updBypBadge() {
  const bb = $('#bypBadge'); bb.hidden = !C.bypass && !holding;
  bb.textContent = C.bypass ? 'ОБРАБОТКА ВЫКЛЮЧЕНА' : ST.monitorRaw ? 'В НАУШНИКАХ — ОБРАБОТКА' : 'В НАУШНИКАХ — ОРИГИНАЛ';
}

// ---------- spectrogram: scrolling spectrum history, steady rings highlighted ----------
// Drawn on each meters event (not on a timer or rAF). History lives in two ring-buffer images (before / after):
// each event writes one column, and only that column goes to the offscreen canvas.
const WF_N = 300, WF_LO = -95, WF_HI = -20, WF_GUT = 150, WF_HEAT = [234, 179, 8];
const WF = { mode: 'spec', src: 'before', p: WF_N - 1, n: 0, off: null, ctx: null, img: {}, stale: true, live: [], hov: -1, last: 0, dt: 0.033,
  marks: Array.from({ length: 6 }, () => ({ on: false, x: 0, y: 0, w: 0, h: 0, f: 0, prom: 0 })) };
const WF_LUT = (() => {
  const stops = [[0, 0, 0, 0], [0.3, 13, 27, 42], [0.55, 42, 77, 102], [0.8, 143, 184, 204], [1, 242, 247, 250]], lut = new Uint8ClampedArray(256 * 3);
  for (let i = 0; i < 256; i++) {
    const v = i / 255; let k = 1; while (k < stops.length - 1 && stops[k][0] < v) k++;
    const [a, b] = [stops[k - 1], stops[k]], t = (v - a[0]) / (b[0] - a[0]);
    for (let j = 0; j < 3; j++) lut[i * 3 + j] = a[j + 1] + (b[j + 1] - a[j + 1]) * t;
  }
  return lut;
})();
function wfInit() {
  WF.off = document.createElement('canvas'); WF.off.width = WF_N; WF.off.height = NB; WF.ctx = WF.off.getContext('2d');
  ['before', 'after'].forEach(k => { const im = WF.ctx.createImageData(WF_N, NB); for (let i = 3; i < im.data.length; i += 4) im.data[i] = 255; WF.img[k] = im; });
}
function wfCol(im, arr, heat) {
  const d = im.data, x = WF.p;
  for (let i = 0; i < NB; i++) {
    const o = ((NB - 1 - i) * WF_N + x) * 4, v = clamp((arr[i] - WF_LO) / (WF_HI - WF_LO), 0, 1), li = (v * 255 | 0) * 3;
    let r = WF_LUT[li], g = WF_LUT[li + 1], b = WF_LUT[li + 2];
    if (heat) { const k = clamp((heat[i] - 1) / 3, 0, 1) * 0.85; if (k > 0) { const br = 0.5 + 0.5 * v; r += (WF_HEAT[0] * br - r) * k; g += (WF_HEAT[1] * br - g) * k; b += (WF_HEAT[2] * br - b) * k; } }
    d[o] = r; d[o + 1] = g; d[o + 2] = b;
  }
}
const wfVisible = () => WF.mode === 'wf' && !$('#view-simple').hidden;
function wfPush(m) {
  const sb = m.spectrumBefore, sa = m.spectrumAfter; if (!sb || sb.length !== NB) return;
  if (!WF.off) wfInit();
  const now = performance.now(); if (WF.last) WF.dt += (clamp((now - WF.last) / 1000, 0.005, 0.5) - WF.dt) * 0.05; WF.last = now;
  WF.p = (WF.p + 1) % WF_N; WF.n = Math.min(WF_N, WF.n + 1);
  wfCol(WF.img.before, sb, m.resHeat && m.resHeat.length === NB ? m.resHeat : null);
  wfCol(WF.img.after, sa && sa.length === NB ? sa : sb, null);
  WF.live = Array.isArray(m.liveRes) ? m.liveRes : [];
  if (!wfVisible()) { WF.stale = true; return; }
  if (!WF.stale) WF.ctx.putImageData(WF.img[WF.src], 0, 0, WF.p, 0, 1, NB);
  drawWf();
}
// Bin i of the spectrum sits at FB[i]; rows of the image go from the top bin down.
const wfY = (f, ph) => ph * (1 - (Math.log(f / FB[0]) / Math.log(FB[NB - 1] / FB[0]) * (NB - 1) + 0.5) / NB);
const fmtHz = f => f >= 1000 ? String(+(f / 1000).toFixed(1)) + ' кГц' : Math.round(f) + ' Гц';
const resOnNear = f => M.res.on && M.res.rb.some(b => b.on && Math.abs(Math.log2(b.p.f.v / f)) < 0.1);
function drawWf() {
  const cv = $('#wfCv'); if (!cv) return;
  const [c, w, h] = fit(cv), gw = Math.max(60, w - WF_GUT), ph = h - 20;
  if (!WF.off) { tag(c, gw / 2, ph / 2, 'нет сигнала', '#707070', 'center'); return; }
  if (WF.stale) { WF.ctx.putImageData(WF.img[WF.src], 0, 0); WF.stale = false; }
  // Oldest column is the one after the write position; newest ends at the right edge.
  const p1 = WF.p + 1, n1 = WF_N - p1, split = Math.round(n1 / WF_N * gw);
  c.imageSmoothingEnabled = true;
  if (n1 > 0) c.drawImage(WF.off, p1, 0, n1, NB, 0, 0, split, ph);
  c.drawImage(WF.off, 0, 0, p1, NB, split, 0, gw - split, ph);
  if (WF.n < WF_N) { c.fillStyle = '#000'; c.fillRect(0, 0, Math.round((WF_N - WF.n) / WF_N * gw), ph); }
  // Frequency grid over the picture.
  c.font = '10px ' + MONO; c.textBaseline = 'middle'; c.lineWidth = 1;
  [[100, '100'], [200, '200'], [500, '500'], [1000, '1к'], [2000, '2к'], [5000, '5к'], [10000, '10к']].forEach(([f, l]) => {
    const y = Math.round(wfY(f, ph)) + 0.5; c.strokeStyle = 'rgba(255,255,255,.07)'; c.beginPath(); c.moveTo(0, y); c.lineTo(gw, y); c.stroke();
    c.fillStyle = 'rgba(0,0,0,.55)'; c.fillRect(3, y - 7, c.measureText(l).width + 6, 13); c.fillStyle = '#a1a1a1'; c.fillText(l, 6, y);
  });
  const secs = WF_N * WF.dt;
  c.fillStyle = '#4a4a4a'; c.textBaseline = 'bottom';
  c.fillText('−' + Math.round(secs) + ' с', 4, h - 3); c.textAlign = 'center'; c.fillText('−' + Math.round(secs / 2) + ' с', gw / 2, h - 3); c.textAlign = 'right'; c.fillText('сейчас', gw - 2, h - 3); c.textAlign = 'left';
  // Gutter: the current spectrum as a profile, then the labelled rings.
  line(c, [[gw + 0.5, 0], [gw + 0.5, ph]], '#1f1f1f', 1);
  const src = WF.src === 'after' && live() ? tAFT : tBEF, px = gw + 4, pw = 36;
  c.beginPath(); for (let i = 0; i < NB; i++) { const y = wfY(FB[i], ph), x = px + clamp((src[i] - WF_LO) / (WF_HI - WF_LO), 0, 1) * pw; i ? c.lineTo(x, y) : c.moveTo(x, y); }
  c.strokeStyle = '#5a5a5a'; c.lineWidth = 1; c.stroke();
  if (M.res.on) M.res.rb.forEach((b, i) => { if (!b.on) return; const y = wfY(clamp(b.p.f.v, FB[0], FB[NB - 1]), ph); c.beginPath(); c.arc(px + pw + 2, y, 2.5, 0, 7); c.fillStyle = MBC[i]; c.fill(); });
  const L = WF.live, n = Math.min(6, L.length), lx = gw + 46, lw = w - lx - 4;
  WF.marks.forEach(mk => mk.on = false);
  if (!n) { c.font = '11px ' + MONO; c.fillStyle = '#4a4a4a'; c.fillText('звона нет', lx, 14); return; }
  // Place labels at their frequency, then push apart so they don't overlap (list is sorted by frequency: bottom up).
  for (let k = 0; k < n; k++) { const mk = WF.marks[k], r = L[n - 1 - k]; mk.on = true; mk.f = fin(r.f, 1000); mk.prom = fin(r.prom, 0); mk.per = clamp(fin(r.persist, 1), 0, 1); mk.ty = wfY(clamp(mk.f, FB[0], FB[NB - 1]), ph); mk.y = mk.ty - 10; }
  for (let k = 1; k < n; k++) { const a = WF.marks[k - 1], b = WF.marks[k]; if (b.y < a.y + 22) b.y = a.y + 22; }
  const over = WF.marks[n - 1].y + 20 - ph; if (over > 0) for (let k = 0; k < n; k++) WF.marks[k].y -= over;
  for (let k = 0; k < n; k++) { const mk = WF.marks[k]; if (mk.y < 0) mk.y = 0; if (k && mk.y < WF.marks[k - 1].y + 22) mk.y = WF.marks[k - 1].y + 22; }
  c.font = '500 11px ' + MONO; c.textBaseline = 'middle';
  for (let k = 0; k < n; k++) {
    const mk = WF.marks[k], al = 0.45 + 0.55 * mk.per, hov = WF.hov === k, given = resOnNear(mk.f), col = 'rgba(234,179,8,' + al + ')';
    c.strokeStyle = 'rgba(234,179,8,' + (0.25 * al) + ')'; c.setLineDash([3, 4]); c.beginPath(); c.moveTo(0, mk.ty); c.lineTo(gw, mk.ty); c.stroke(); c.setLineDash([]);
    c.strokeStyle = col; c.beginPath(); c.moveTo(gw - 6, mk.ty); c.lineTo(lx, mk.y + 10); c.stroke();
    mk.x = lx; mk.w = lw; mk.h = 20;
    c.beginPath(); c.roundRect(mk.x, mk.y, mk.w, mk.h, 6); c.fillStyle = hov ? '#eab308' : 'rgba(234,179,8,' + (0.12 * al) + ')'; c.fill(); c.strokeStyle = col; c.stroke();
    c.fillStyle = hov ? '#000' : col;
    c.fillText(fmtHz(mk.f) + ' +' + Math.round(mk.prom) + ' дБ' + (given ? ' ✓' : ''), mk.x + 7, mk.y + 10.5);
  }
}
function wfHit(x, y) { for (let k = 0; k < WF.marks.length; k++) { const mk = WF.marks[k]; if (mk.on && x >= mk.x && x <= mk.x + mk.w && y >= mk.y - 2 && y <= mk.y + mk.h + 2) return k; } return -1; }
(() => {
  const cv = $('#wfCv'), pos = e => { const r = cv.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
  cv.onpointermove = e => { const k = wfHit(...pos(e)); if (k !== WF.hov) { WF.hov = k; drawWf(); } cv.style.cursor = k >= 0 ? 'pointer' : 'default'; cv.title = k >= 0 ? 'Отдать эту частоту антирезонансу' : ''; };
  cv.onpointerleave = () => { if (WF.hov >= 0) { WF.hov = -1; drawWf(); } };
  cv.onclick = e => { const k = wfHit(...pos(e)); if (k >= 0) sendToRes(WF.marks[k].f, WF.marks[k].prom); };
})();
// A steady ring goes to the resonance suppressor: a band already near it, else the first free band, else the nearest one.
function sendToRes(f, prom) {
  const m = M.res, d = b => Math.abs(Math.log2(b.p.f.v / f));
  let i = m.rb.findIndex(b => b.on && d(b) < 0.1);
  if (i < 0) i = m.rb.findIndex(b => !b.on);
  if (i < 0) { i = 0; m.rb.forEach((b, k) => { if (d(b) < d(m.rb[i])) i = k; }); }
  const b = m.rb[i];
  b.p.f.v = Math.round(clamp(f, 40, 18000)); b.p.q.v = +clamp(4 + fin(prom, 4), 5, 12).toFixed(1); b.on = true;
  m.sel = i; m.on = true;
  sendOn('res'); sendResBands(); edited('res');
  if (selMod === 'res' && !$('#view-detail').hidden) renderParams();
  toast('Резонанс ' + fmtHz(f) + ' отдан антирезонансу');
  if (wfVisible()) drawWf();
}
function setSpecMode(mode) {
  WF.mode = mode; WF.stale = true; WF.hov = -1;
  $$('#specSeg button').forEach(b => b.classList.toggle('on', b.dataset.v === mode));
  const wf = mode === 'wf';
  $('#specCv').hidden = wf; $('#wfCv').hidden = !wf; $('#specLeg').hidden = wf; $('#wfSrc').hidden = !wf; $('#wfHint').hidden = !wf;
  $('#cvWrap').classList.toggle('tall', wf);
  if (wf && !$('#view-simple').hidden) drawWf();
}
$('#specSeg').onclick = e => { const b = e.target.closest('button'); if (b) setSpecMode(b.dataset.v); };
$('#wfSrc').onclick = e => {
  const b = e.target.closest('button'); if (!b) return;
  WF.src = b.dataset.v; WF.stale = true;
  $$('#wfSrc button').forEach(x => x.classList.toggle('on', x === b));
  if (wfVisible()) drawWf();
};

function setMeter(sel, db, key, dt) {
  const el = $(sel), n = clamp((fin(db, -120) + 60) / 60, 0, 1); S.pk[key] = Math.max(n, S.pk[key] - dt * 0.35);
  el.firstChild.style.width = (1 - n) * 100 + '%'; const b = el.lastChild; b.style.left = `calc(${S.pk[key] * 100}% - 2px)`; b.style.opacity = S.pk[key] > 0.01 ? 0.85 : 0;
}

// ---------- sidebar: devices, outputs, latency ----------
const NOTES = {
  exclusive: 'Монопольный режим — короткий путь до наушников. Пока программа работает, наушники заняты только VoiceChain: звук игр и браузера в них пропадёт.',
  shared: 'Работает с любым устройством и не мешает другим программам. Задержка зависит от драйвера: для созвонов и записи это не важно, для пения лучше монопольный.',
  asio: 'ASIO — самая маленькая задержка: микрофон и наушники идут напрямую через драйвер звуковой карты, минуя Windows. В виртуальный кабель звук по-прежнему уходит через Windows. Пока VoiceChain работает, другие ASIO-программы (DAW) могут не получить карту.',
};
const isAsio = () => ST.mode === 'asio' && !!ST.asioDriver;
const drvValue = () => isAsio() ? 'asio|' + ST.asioDriver : ST.mode === 'asio' ? 'shared' : ST.mode;
const asioLive = () => isAsio() && running && ASIO && ASIO.driver === ST.asioDriver;
function updLatency() {
  const m = S.m, asio = isAsio(), live = asioLive();
  if ($('#drv').value !== drvValue()) $('#drv').value = drvValue();
  $('#drvNote').textContent = NOTES[asio ? 'asio' : ST.mode] || '';
  const fixed = live && ASIO.minBuffer === ASIO.maxBuffer;
  const buf = live ? ASIO.bufferFrames : ST.bufferFrames;
  $('#bufSeg').classList.toggle('dis', ST.mode === 'shared' || fixed);
  $$('#bufSeg button').forEach(b => b.classList.toggle('on', +b.dataset.b === buf));
  $('#asioActs').hidden = !live;
  if (live) $('#asioFmt').textContent = (fixed ? 'буфер ' + buf + ' задаётся в панели драйвера · ' : buf !== ST.bufferFrames ? 'драйвер выбрал буфер ' + buf + ' · ' : '') + +(ASIO.sampleRate / 1000).toFixed(1) + ' кГц';
  if (!m || !running) {
    ['#latN', '#lIn', '#lPr', '#lOut', '#latChipN'].forEach(s => $(s).textContent = '—');
    ['#lbIn', '#lbPr', '#lbOut', '#lcIn', '#lcPr', '#lcOut'].forEach(s => $(s).style.width = '0');
    $('#latBox').className = 'lat-n'; $('#latChipN').className = '';
    return;
  }
  const i = fin(m.latencyInMs, 0), pr = fin(m.latencyProcessMs, 0), o = fin(m.latencyOutMs, 0), tot = i + pr + o, sc = v => clamp(v / 25 * 100, 0, 100) + '%';
  const speed = tot < 10 ? '' : tot < 20 ? 'mid' : 'slow';
  $('#latN').textContent = tot.toFixed(1); $('#latBox').className = 'lat-n' + (speed ? ' ' + speed : '');
  $('#latChipN').textContent = tot.toFixed(1).replace('.', ',') + ' мс'; $('#latChipN').className = speed;
  const part = v => tot > 0 ? v / tot * 100 + '%' : '0';
  $('#lcIn').style.width = part(i); $('#lcPr').style.width = part(pr); $('#lcOut').style.width = part(o);
  $('#lbIn').style.width = sc(i); $('#lbPr').style.width = pr > 0 ? sc(pr) : '0'; $('#lbOut').style.width = sc(o);
  $('#lIn').textContent = i.toFixed(1) + ' мс'; $('#lPr').textContent = pr.toFixed(1) + ' мс'; $('#lOut').textContent = o.toFixed(1) + ' мс';
  if (m.cableLatencyMs > 0) $('#cbNote').textContent = 'В виртуальный кабель звук уходит с запасом ~' + Math.round(m.cableLatencyMs) + ' мс, чтобы Discord не ловил треск. На то, как ты слышишь себя, это не влияет.';
}

function audioCfg() {
  return { inputId: ST.inputId, inputChannel: ST.inputChannel, monitorId: ST.monitorId, cableId: ST.cableId, mode: ST.mode, bufferFrames: ST.bufferFrames,
    asioDriver: ST.asioDriver, asioInput: ST.asioInput, asioOutput: ST.asioOutput };
}
function applyAudio() {
  const cfg = audioCfg();
  setState('wait', 'Перезапуск звука…');
  return VC.setAudio(cfg).then(() => refreshStatus()).then(loadAsio).catch(e => { ASIO = null; showEngine({ running: false, message: errText(e) }); renderDevices(); });
}
function loadAsio() {
  return VC.getAsioInfo().then(i => { ASIO = i || null; renderDevices(); updLatency(); }).catch(() => {});
}

function opt(value, label, sel) { return `<option value="${esc(value)}"${sel ? ' selected' : ''}>${esc(label)}</option>`; }
let cableManual = false;
function renderDrivers() {
  const drivers = DEV.asio || [];
  let h = opt('exclusive', 'WASAPI монопольный', ST.mode === 'exclusive') + opt('shared', 'WASAPI общий (совместимость)', ST.mode === 'shared' || (ST.mode === 'asio' && !ST.asioDriver));
  drivers.forEach(d => h += opt('asio|' + d, 'ASIO — ' + d, isAsio() && ST.asioDriver === d));
  if (isAsio() && !drivers.includes(ST.asioDriver)) h += `<option value="${esc('asio|' + ST.asioDriver)}" selected disabled>ASIO — ${esc(ST.asioDriver)} (не найден)</option>`;
  if (!drivers.length) h += '<option disabled>ASIO — драйверов не найдено</option>';
  $('#drv').innerHTML = h;
}
// ASIO channel names come from the running driver; before it starts we only know the numbers.
function asioNames(list, fallback, n) { return list && list.length ? list : Array.from({ length: n }, (_, i) => fallback + ' ' + (i + 1)); }
function renderDevices() {
  const ins = DEV.inputs || [], outs = DEV.outputs || [], cable = DEV.cable;
  renderDrivers();
  let h;
  if (isAsio()) {
    const live = ASIO && ASIO.driver === ST.asioDriver;
    const names = asioNames(live && ASIO.inputs, 'Вход', 2);
    h = '';
    names.forEach((nm, i) => h += opt('asio|' + i, 'Вход ' + (i + 1) + (nm !== 'Вход ' + (i + 1) ? ' — ' + nm : ''), ST.asioInput === i));
    $('#inDev').innerHTML = h;
    const on = asioNames(live && ASIO.outputs, 'Выход', 2);
    h = '';
    for (let i = 0; i < on.length; i += 2) {
      const pair = on[i + 1] !== undefined ? 'Выходы ' + (i + 1) + '–' + (i + 2) : 'Выход ' + (i + 1);
      h += opt('asio|' + i, pair + ' — ' + on[i] + (on[i + 1] !== undefined ? ' / ' + on[i + 1] : ''), ST.asioOutput === i);
    }
    $('#hpDev').innerHTML = h;
  } else {
    const dIn = ins.find(d => d.isDefault);
    h = opt('', 'По умолчанию в Windows' + (dIn ? ' — ' + dIn.name : ''), !ST.inputId);
    ins.forEach(d => {
      h += opt(d.id + '|', d.name, ST.inputId === d.id && ST.inputChannel == null);
      if (d.channels > 1) for (let c = 0; c < Math.min(d.channels, 8); c++) h += opt(d.id + '|' + c, d.name + ' · Вход ' + (c + 1), ST.inputId === d.id && ST.inputChannel === c);
    });
    if (ST.inputId && !ins.some(d => d.id === ST.inputId)) h += `<option value="${esc(ST.inputId)}|" selected disabled>Отключено: выбранный микрофон</option>`;
    $('#inDev').innerHTML = h;

    const cableId = cable && cable.id, mons = outs.filter(d => d.id !== cableId && d.id !== ST.cableId);
    const dOut = outs.find(d => d.isDefault);
    h = opt('', 'По умолчанию в Windows' + (dOut ? ' — ' + dOut.name : ''), !ST.monitorId);
    mons.forEach(d => h += opt(d.id, d.name, ST.monitorId === d.id));
    if (ST.monitorId && !outs.some(d => d.id === ST.monitorId)) h += `<option value="${esc(ST.monitorId)}" selected disabled>Отключено: выбранные наушники</option>`;
    $('#hpDev').innerHTML = h;
  }

  h = opt('', cable ? 'Найти сам — ' + cable.name : 'Найти сам', !ST.cableId);
  outs.forEach(d => h += opt(d.id, d.name, ST.cableId === d.id));
  if (ST.cableId && !outs.some(d => d.id === ST.cableId)) h += `<option value="${esc(ST.cableId)}" selected disabled>Отключено: выбранный кабель</option>`;
  $('#cbDev').innerHTML = h;

  const missing = !cable && !ST.cableId && !cableManual;
  $('#cbCard').classList.toggle('missing', missing);
  $$('.cb-ok').forEach(e => e.hidden = missing);
  $$('.cb-miss').forEach(e => e.hidden = !missing);
  $('#cbOn').disabled = missing;
  // The selects live in Settings; the sidebar only names what is chosen.
  const chosen = sel => { const o = $(sel).selectedOptions[0]; return o ? o.textContent.replace(/^По умолчанию в Windows — /, '') : ''; };
  $('#inName').textContent = chosen('#inDev'); $('#inName').title = $('#inName').textContent;
  $('#hpName').textContent = chosen('#hpDev'); $('#hpName').title = $('#hpName').textContent;
  updOutputs();
  fsRender();
}
function updOutputs() {
  const missing = $('#cbCard').classList.contains('missing');
  $('#hpOn').classList.toggle('on', ST.monitorEnabled); $('#hpCard').classList.toggle('off', !ST.monitorEnabled);
  $('#cbOn').classList.toggle('on', ST.cableEnabled && !missing); $('#cbCard').classList.toggle('off', !ST.cableEnabled && !missing);
}
function loadDevices() {
  return VC.listDevices().then(d => { DEV = d || DEV; renderDevices(); }).then(loadAsio).catch(e => toast('Не удалось получить список устройств: ' + errText(e)));
}

$('#inDev').onchange = e => {
  const [id, ch] = e.target.value.split('|');
  if (id === 'asio') ST.asioInput = +ch;
  else { ST.inputId = id || null; ST.inputChannel = ch === undefined || ch === '' ? null : +ch; }
  applyAudio();
};
$('#hpDev').onchange = e => {
  const v = e.target.value;
  if (v.startsWith('asio|')) ST.asioOutput = +v.slice(5); else ST.monitorId = v || null;
  applyAudio();
};
$('#cbDev').onchange = e => { ST.cableId = e.target.value || null; renderDevices(); applyAudio(); };
$('#drv').onchange = e => {
  const v = e.target.value;
  if (v.startsWith('asio|')) {
    const d = v.slice(5);
    if (ST.asioDriver !== d) { ST.asioInput = 0; ST.asioOutput = 0; }
    ST.mode = 'asio'; ST.asioDriver = d;
  } else ST.mode = v;
  ASIO = null; renderDevices(); updLatency(); applyAudio();
};
$('#asioPanel').onclick = () => VC.openAsioPanel().then(() => toast('Панель драйвера открыта. Если сменишь там буфер, звук перезапустится сам')).catch(e => toast(errText(e)));
$('#bufSeg').onclick = e => { const b = e.target.closest('button'); if (!b) return; ST.bufferFrames = +b.dataset.b; updLatency(); applyAudio(); };
$('#cbRecheck').onclick = () => loadDevices().then(() => toast(DEV.cable ? 'Кабель найден: ' + DEV.cable.name : 'Кабель пока не найден'));
$('#cbManual').onclick = () => { cableManual = true; renderDevices(); };

const SLIDERS = [['inGain', 'inGainV', 'input_gain_db', 'inputGainDb', 0], ['hpVol', 'hpVolV', 'monitor_gain_db', 'monitorGainDb', -6], ['cbVol', 'cbVolV', 'cable_gain_db', 'cableGainDb', 0]];
function paintSlider(el, vid) { el.style.setProperty('--p', (el.value - el.min) / (el.max - el.min) * 100 + '%'); $('#' + vid).textContent = fmtDb(+el.value); }
SLIDERS.forEach(([id, vid, ctl, key, def]) => {
  const el = $('#' + id);
  const send = () => { paintSlider(el, vid); ST[key] = +el.value; sendCtl(ctl, +el.value); };
  el.addEventListener('input', send);
  el.addEventListener('dblclick', () => { el.value = def; send(); });
});
function paintSliders() { SLIDERS.forEach(([id, vid, , key]) => { const el = $('#' + id); el.value = ST[key]; paintSlider(el, vid); }); }
$('#hpOn').onclick = () => { ST.monitorEnabled = !ST.monitorEnabled; updOutputs(); sendCtl('monitor_enabled', ST.monitorEnabled); };
$('#cbOn').onclick = () => { ST.cableEnabled = !ST.cableEnabled; updOutputs(); sendCtl('cable_enabled', ST.cableEnabled); };

// ---------- engine state, banners, status bar ----------
let running = false, engineMsg = null;
function setState(cls, text) { const el = $('#sbState'); el.className = 'st ' + cls; el.lastChild.textContent = text; }
const ICON_ERR = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><circle cx="8" cy="8" r="6.5"/><path d="M8 4.5v4M8 11v.01"/></svg>';
const ICON_MUTE = '<svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="5.5" y="1.5" width="5" height="8" rx="2.5"/><path d="M3 7.5a5 5 0 0 0 8.2 3.8M13 7.5v0M8 12.5v2M2 2l12 12"/></svg>';
function renderBanners() {
  const box = $('#banners'); let h = '';
  if (C.cableMuted) h += `<div class="mutebar">${ICON_MUTE}Заглушено для Discord<span>— в кабель идёт тишина, в наушниках слышно как обычно</span><button class="btn sm" data-act="unmute">Включить звук</button></div>`;
  const dz = dropoutAdvice();
  if (dz) {
    const pct = v => Math.round(v * 100) + ' %';
    const why = dz.slow
      ? `Обработка не успевает: самый медленный буфер занял ${pct(XR.peak)} отведённого ему времени.`
      : `Звуковое устройство не успевает с буфером ${dz.buf} сэмплов.`;
    const fix = dz.next
      ? `Буфер ${dz.next} добавит около ${dz.extraMs.toFixed(1)} мс задержки, зато звук пойдёт без щелчков.`
      : dz.shared ? 'В общем режиме размер буфера выбирает Windows — попробуй монопольный режим или ASIO.'
      : dz.slow ? 'Выключи модули, которые сейчас не нужны, или закрой тяжёлые программы.'
      : 'Буфер уже самый большой — закрой тяжёлые программы или обнови драйвер звуковой карты.';
    h += `<div class="bn warn"><div class="bi">${ICON_ERR}</div><div><b>Звук прерывается — слышны щелчки</b><p>${why} ${fix}</p>${dz.next ? `<div class="acts"><button class="btn sm primary" data-act="bufup" data-b="${dz.next}">Увеличить буфер до ${dz.next}</button></div>` : ''}</div><button class="x" data-act="hidedrop" title="Скрыть на минуту">✕</button></div>`;
  }
  if (!running && engineMsg) h += `<div class="bn err"><div class="bi">${ICON_ERR}</div><div><b>Звук остановлен</b><p>${esc(engineMsg)}</p><div class="acts"><button class="btn sm primary" data-act="retry">Повторить</button><button class="btn sm" data-act="device">Выбрать другое устройство</button></div></div><button class="x" data-act="hide" title="Скрыть">✕</button></div>`;
  box.innerHTML = h;
}
$('#banners').onclick = e => {
  const b = e.target.closest('[data-act]'); if (!b) return;
  const a = b.dataset.act;
  if (a === 'unmute') { C.cableMuted = false; renderBanners(); VC.setControl('cable_muted', false).catch(er => toast(errText(er))); }
  else if (a === 'retry') applyAudio();
  else if (a === 'device') { openSettings('dev'); $('#inDev').focus(); }
  else if (a === 'hide') { engineMsg = null; renderBanners(); }
  else if (a === 'hidedrop') { XR.hideUntil = performance.now() + 60000; renderBanners(); }
  else if (a === 'bufup') { ST.bufferFrames = +b.dataset.b; XR.times = []; renderBanners(); updLatency(); applyAudio(); }
};
function showEngine(st) {
  running = !!(st && st.running);
  engineMsg = st && st.message ? st.message : null;
  if (running) setState('', 'Работает');
  else if (engineMsg) setState('err', 'Остановлено');
  else setState('off', 'Звук не запущен');
  renderBanners(); updLatency();
}
function refreshStatus() { return VC.getEngineStatus().then(showEngine).catch(() => {}); }
function updStatusBar() {
  const m = S.m, fresh = m && performance.now() - S.lastMeters < 1500;
  $('#sbRate').textContent = fresh && m.sampleRate ? +(m.sampleRate / 1000).toFixed(1) + ' кГц' : '';
  $('#sbBuf').textContent = fresh && m.periodFrames ? 'буфер ' + m.periodFrames : '';
  const pct = v => Math.round(fin(v, 0) * 100) + ' %', n = XR.times.length;
  $('#sbCpu').className = fresh && XR.peak >= 0.9 ? 'bad' : fresh && XR.peak >= 0.6 ? 'warn' : '';
  $('#sbCpu').textContent = fresh ? 'нагрузка ' + pct(m.callbackLoad) + ' · пик ' + pct(XR.peak) : '';
  $('#sbCpu').title = fresh ? 'Какая доля времени каждого буфера уходит на обработку. Пик около 100 % — звук начнёт прерываться.' : '';
  $('#sbX').className = fresh && n ? 'bad' : '';
  $('#sbX').textContent = fresh ? (n ? 'сбоев за минуту: ' + n : 'без сбоев') : '';
  $('#sbX').title = fresh ? 'Сбой — пропуск звука, слышен как щелчок. Всего с запуска: ' + (m.xruns || 0) : '';
  const key = JSON.stringify(dropoutAdvice());
  if (key !== XR.key) { XR.key = key; renderBanners(); }
}

// ---------- dropouts: slow callbacks and xruns ----------
// The average load hides the single slow buffer that clicks, so the status bar shows the worst
// callback of the last two seconds, and the xrun counter becomes "how many in the last minute".
const XR = { last: null, times: [], peak: 0, peakT: 0, hideUntil: 0, key: '' };
function trackDropouts(m) {
  const now = performance.now(), total = m.xruns || 0;
  if (XR.last === null || total < XR.last) XR.last = total;
  for (let k = XR.last; k < total && XR.times.length < 500; k++) XR.times.push(now);
  XR.last = total;
  XR.times = XR.times.filter(t => now - t < 60000);
  const p = fin(m.callbackLoadPeak, 0);
  if (p >= XR.peak || now - XR.peakT > 2000) { XR.peak = p; XR.peakT = now; }
}
// Shown after two or more dropouts within ten seconds; null otherwise.
function dropoutAdvice() {
  const now = performance.now();
  if (!running || now < XR.hideUntil || XR.times.filter(t => now - t < 10000).length < 2) return null;
  const m = S.m || {}, buf = m.periodFrames || ST.bufferFrames, rate = m.sampleRate || 48000;
  const next = $('#bufSeg').classList.contains('dis') ? 0 : $$('#bufSeg button').map(b => +b.dataset.b).find(s => s > buf) || 0;
  return { slow: XR.peak >= 0.8, buf, next, extraMs: next ? 2 * (next - buf) / rate * 1000 : 0, shared: ST.mode === 'shared' };
}

function applyControls(c) {
  if (!c) return;
  C.bypass = !!c.bypass; C.cableMuted = !!c.cableMuted;
  const on = !C.bypass || holding;
  $('#power').classList.toggle('on', on); $('#power span').textContent = on ? 'Обработка включена' : 'Обработка выключена';
  renderBanners();
}
$('#power').onclick = () => {
  const next = !C.bypass; holding = false;
  applyControls({ bypass: next, cableMuted: C.cableMuted });
  VC.setControl('bypass', next).catch(e => toast(errText(e)));
};
const hb = $('#holdBtn');
// Comparison is headphones-only: Discord keeps getting the processed voice while the button is held.
hb.addEventListener('pointerdown', () => { if (C.bypass) return; holding = true; VC.setControl('monitor_audition', true).catch(e => toast(errText(e))); });
['pointerup', 'pointerleave', 'pointercancel'].forEach(ev => hb.addEventListener(ev, () => {
  if (!holding) return; holding = false; VC.setControl('monitor_audition', false).catch(e => toast(errText(e)));
}));
function updHpSrc() {
  $$('#hpSrc button').forEach(b => b.classList.toggle('on', (b.dataset.v === '1') === !!ST.monitorRaw));
  $('#hpSrc').title = ST.monitorRaw ? 'Слышишь себя как есть, без обработки. В Discord уходит обработанный голос' : 'Слышишь себя уже обработанным. В Discord всегда уходит обработанный голос';
  hb.title = ST.monitorRaw ? 'Пока держишь — в наушниках обработанный звук' : 'Пока держишь — в наушниках необработанный звук (в Discord всё равно обработанный)';
}
$('#hpSrc').onclick = e => {
  const b = e.target.closest('button'); if (!b) return;
  ST.monitorRaw = b.dataset.v === '1'; updHpSrc(); sendCtl('monitor_raw', ST.monitorRaw);
};

// ---------- voice wizard: goals, a short recording, a report, then apply or compare ----------
const WZ_USAGE = [
  { id: 'stream', name: 'Стрим', d: 'Игры и трансляции: чисто, бодро, без лишнего шума' },
  { id: 'podcast', name: 'Подкаст', d: 'Долгий разговор: ровно, тепло, не утомляет' },
  { id: 'voiceover', name: 'Озвучка', d: 'Ролики и закадр: чисто, плотно, разборчиво' },
  { id: 'radio', name: 'Радио-диктор', d: 'Глубокий плотный голос, как в эфире' },
  { id: 'vocal', name: 'Вокал', d: 'Пение: бережно, без пережатия' },
  { id: 'call', name: 'Созвоны', d: 'Discord, Zoom, Telegram: понятно и без шума' },
];
const WZ_ACC = [
  { id: 'deep', name: 'Глубина и грудь', d: 'Больше низа и «груди» в голосе' },
  { id: 'warm', name: 'Тепло', d: 'Мягче и бархатнее' },
  { id: 'bright', name: 'Яркость и разборчивость', d: 'Слова чётче, голос ближе' },
  { id: 'air', name: 'Воздух', d: 'Лёгкий блеск сверху' },
  { id: 'dense', name: 'Плотность', d: 'Ровный, «собранный» голос' },
  { id: 'natural', name: 'Естественность', d: 'Как в жизни, минимум окраски' },
];
const WZ_FIX = [
  { id: 'noise', name: 'Шум фона', d: 'Вентилятор, улица, гул компьютера' },
  { id: 'boom', name: 'Гул и бубнение', d: 'Голос «в бочке», слишком много низа' },
  { id: 'sibilance', name: 'Свист „с/ш“', d: 'Резкие шипящие режут уши' },
  { id: 'resonance', name: 'Звон/резонансы', d: 'Комната или микрофон звенят на одной ноте' },
  { id: 'level', name: 'Скачет громкость', d: 'То тихо, то громко' },
  { id: 'breath', name: 'Слышно вдохи', d: 'Вдохи между фразами слишком заметны' },
];
const WZ_TEXT = 'Шесть чашек горячего чая стоят на широком столе у раскрытого окна. Щедрый сосед принёс свежие сливы, черешню и сочные груши. Ранним утром рыбаки вышли в море, и сильный ветер шумел в парусах. Чистая речь звучит спокойно, ровно и разборчиво. Саша считает шаги, а старые часы на стене тихо тикают.';
const WZ_STEPS = ['Для чего', 'Акцент', 'Что мешает', 'Микрофон', 'Запись', 'Отчёт'];
const WZ_SPEECH = 20, WZ_MIN = 12, WZ_MAX = 60;
const WZ = { step: 0, rec: 'idle', st: null, poll: null, inflight: false, clipT: 0, report: null, err: null,
  goals: { usage: 'radio', accents: {}, fixes: {}, strength: 70, mic: 'none', room: 'neutral' } };
const wzGoals = () => {
  const g = WZ.goals, flags = (list, sel) => Object.fromEntries(list.map(o => [o.id, !!sel[o.id]]));
  return { usage: g.usage, accents: flags(WZ_ACC, g.accents), fixes: flags(WZ_FIX, g.fixes), strength: g.strength / 100, mic: g.mic, room: g.room };
};
function wzOpen() {
  if (!$('#wz').hidden) return;
  WZ.step = 0; WZ.rec = 'idle'; WZ.report = null; WZ.err = null;
  $('#wz').hidden = false; wzRender();
}
function wzStopPoll() { clearInterval(WZ.poll); WZ.poll = null; WZ.inflight = false; }
function wzClose() {
  wzStopPoll();
  if (WZ.rec === 'rec') VC.voiceCaptureCancel().catch(() => {});
  WZ.rec = 'idle'; $('#wz').hidden = true;
}
const wzOpts = (list, isOn, multi) => `<div class="wz-opts${multi ? ' multi' : ''}">` + list.map(o => `<button class="wz-o${isOn(o.id) ? ' on' : ''}" data-id="${o.id}"><i class="ck"></i><b>${esc(o.name)}</b><span>${esc(o.d)}</span></button>`).join('') + '</div>';
const wzStat = (label, value, sub) => `<div class="wz-st"><span>${esc(label)}</span><b>${esc(value)}</b>${sub ? `<small>${esc(sub)}</small>` : ''}</div>`;
const dbTxt = v => Number.isFinite(v) ? (v < 0 ? '−' : '') + Math.abs(Math.round(v)) + ' дБ' : '—';
function wzRender() {
  const s = WZ.step, g = WZ.goals, body = $('#wzBody'), foot = $('#wzFoot');
  $('#wzSteps').innerHTML = WZ_STEPS.map((n, i) => `<i class="${i < s ? 'done' : i === s ? 'on' : ''}" title="${esc(n)}"></i>`).join('');
  $('#wzStep').textContent = 'Шаг ' + (s + 1) + ' из ' + WZ_STEPS.length + ' · ' + WZ_STEPS[s];
  let h = '', f = '';
  const nav = (next, back = s > 0) => `<button class="linkbtn" data-a="close">Отмена</button><span class="grow"></span>${back ? '<button class="btn" data-a="back">Назад</button>' : ''}${next}`;
  if (s === 0) {
    h = '<div class="wz-q">Для чего тебе голос?</div><p class="wz-sub">От этого зависит, насколько плотным и громким будет звук.</p>' + wzOpts(WZ_USAGE, id => g.usage === id, false);
    f = nav('<button class="btn primary" data-a="next">Дальше</button>');
  } else if (s === 1) {
    h = '<div class="wz-q">На что сделать акцент?</div><p class="wz-sub">Можно выбрать несколько или ни одного.</p>' + wzOpts(WZ_ACC, id => !!g.accents[id], true);
    f = nav('<button class="btn primary" data-a="next">Дальше</button>');
  } else if (s === 2) {
    h = '<div class="wz-q">Что мешает сейчас?</div><p class="wz-sub">Отметь то, что слышишь сам. Остальное подбор найдёт по записи.</p>' + wzOpts(WZ_FIX, id => !!g.fixes[id], true);
    f = nav('<button class="btn primary" data-a="next">Дальше</button>');
  } else if (s === 3) {
    h = `<div class="wz-q">Микрофон и комната</div><p class="wz-sub">Необязательно. Если микрофона нет в списке — оставь «Без коррекции».</p>
      <div class="wz-row"><div class="k-l">Микрофон</div><select class="dd" id="wzMic">${Object.entries(MIC_MODELS).map(([id, v]) => opt(id, v.name, id === g.mic)).join('')}</select></div>
      <div class="wz-row"><div class="k-l">Комната</div><div class="seg full" id="wzRoom">${Object.entries(MIC_ROOMS).map(([id, v]) => `<button data-id="${id}" class="${id === g.room ? 'on' : ''}">${esc(v.name)}</button>`).join('')}</div></div>
      <div class="wz-row"><div class="k-l">Насколько заметно менять звук</div><div class="row wz-sl"><label>Бережно</label><input type="range" id="wzStr" min="0" max="100" step="1" value="${g.strength}"><span class="rv" id="wzStrV">${g.strength} %</span></div><p class="note dim">Влево — лёгкая чистка, вправо — смелая обработка.</p></div>`;
    f = nav('<button class="btn primary" data-a="next">Дальше — запись</button>');
  } else if (s === 4) {
    if (WZ.rec === 'rec') {
      h = `<div class="wz-phase"><span class="pulse"></span><div><b id="wzPh"></b><p id="wzPhS"></p></div></div>
        <div class="wz-read" id="wzRead">${esc(WZ_TEXT)}</div>
        <div class="wz-live">
          <div class="row"><label>Уровень</label><div class="meter" id="wzLvl"><i></i><b></b></div><span class="rv" id="wzLvlV"></span></div>
          <div class="row"><label>Речь</label><div class="wz-prog"><i id="wzProg"></i></div><span class="rv" id="wzSp"></span></div>
        </div>
        <p class="wz-clip" id="wzClip" hidden>Перегруз — говори чуть тише или убавь «Усиление» слева</p>
        <p class="note dim" id="wzTime"></p>`;
      f = `<button class="btn" data-a="cancelRec">Отменить запись</button><span class="grow"></span><button class="btn primary" data-a="finish" id="wzDone" disabled>Готово</button>`;
    } else if (WZ.rec === 'busy') {
      h = '<div class="wz-wait"><span class="spin"></span><b>Слушаю запись и подбираю настройки…</b><p>Это займёт несколько секунд. Пока ничего не меняется.</p></div>';
      f = '<span class="grow"></span>';
    } else if (WZ.rec === 'err') {
      h = `<div class="bn err"><div class="bi">${ICON_ERR}</div><div><b>Не получилось разобрать запись</b><p>${esc(WZ.err || 'Неизвестная ошибка')}</p></div><span></span></div>
        <p class="note dim">Проверь, что выбран нужный микрофон и уровень на входе шевелится, и запиши ещё раз.</p>`;
      f = nav('<button class="btn primary" data-a="start">Записать заново</button>');
    } else {
      h = `<div class="wz-q">Запись голоса</div>
        <ol class="steps wz-steps-l"><li>Сначала <b>помолчи 3 секунды</b> — так слышно фон комнаты.</li><li>Потом <b>прочитай вслух текст</b>, который появится, обычным голосом — как будешь говорить в эфире. Нужно около ${WZ_SPEECH} секунд речи.</li><li>Нажми «Готово». Ничего не поменяется, пока не нажмёшь «Применить» в отчёте.</li></ol>
        ${!running && VC.available !== false ? '<p class="wz-clip">Звук сейчас не запущен — запись будет пустой. Проверь микрофон слева.</p>' : ''}`;
      f = nav('<button class="btn primary" data-a="start"><span class="rec-dot"></span>Начать запись</button>');
    }
  } else {
    const r = WZ.report || {}, res = Array.isArray(r.resonances) ? r.resonances : [], notes = Array.isArray(r.notes) ? r.notes : [];
    const vt = String(r.voiceType || 'голос');
    h = `<div class="wz-hero"><div><span class="k-l">Тип голоса</span><b>${esc(vt.charAt(0).toUpperCase() + vt.slice(1))}</b></div><p>основной тон ${Math.round(fin(r.f0, 0))} Гц · диапазон ${Math.round(fin(r.f0Low, 0))}–${Math.round(fin(r.f0High, 0))} Гц</p></div>
      <div class="wz-stats">${wzStat('Шум фона', dbTxt(r.noiseDb), Number.isFinite(r.speechDb) ? 'голос ' + dbTxt(r.speechDb) : '')}${wzStat('Голос громче шума', Number.isFinite(r.snr) ? Math.round(r.snr) + ' дБ' : '—', r.snr >= 30 ? 'хорошо' : r.snr >= 18 ? 'терпимо' : 'шумно')}${wzStat('Шипящие', r.sibilanceHz > 0 ? 'около ' + fmtHz(r.sibilanceHz) : '—', '«с», «ш», «щ»')}${wzStat('Вдохов в минуту', Number.isFinite(r.breathsPerMin) ? String(Math.round(r.breathsPerMin)) : '—', '')}</div>
      <div class="wz-row"><div class="k-l">Звенящие частоты</div><div class="mp-c">${res.length ? res.map(x => `<span class="mpc wz-tag">${esc(fmtHz(fin(x.f, 0)))} · +${fin(x.prom, 0).toFixed(1)} дБ</span>`).join('') : '<span class="note dim">не нашлось</span>'}</div></div>
      <div class="wz-chart"><div class="leg"><i class="lg-b" style="background:#707070"></i>Ваш голос<i style="background:#818cf8"></i>Цель<i class="lg-a"></i>После</div><canvas id="wzCv"></canvas></div>
      ${notes.length ? '<ul class="wz-notes">' + notes.map(n => `<li>${esc(n)}</li>`).join('') + '</ul>' : ''}`;
    f = `<button class="btn" data-a="again">Повторить</button><span class="grow"></span><button class="btn" data-a="compare" title="A — как сейчас, B — подобранное. Переключай A/B вверху">Сравнить</button><button class="btn primary" data-a="apply">Применить</button>`;
  }
  body.innerHTML = h; foot.innerHTML = f; body.scrollTop = 0;
  if (s === 3) {
    const sl = $('#wzStr'), paint = () => { sl.style.setProperty('--p', sl.value + '%'); $('#wzStrV').textContent = sl.value + ' %'; };
    paint(); sl.oninput = () => { g.strength = +sl.value; paint(); };
    $('#wzMic').onchange = e => { g.mic = e.target.value; };
    $('#wzRoom').onclick = e => { const b = e.target.closest('button'); if (!b) return; g.room = b.dataset.id; $$('#wzRoom button').forEach(x => x.classList.toggle('on', x === b)); };
  }
  if (s === 4 && WZ.rec === 'rec') wzUpdRec();
  if (s === 5) setTimeout(wzChart, 0);
}
$('#wzBody').onclick = e => {
  const o = e.target.closest('.wz-o'); if (!o) return;
  const g = WZ.goals, id = o.dataset.id;
  if (WZ.step === 0) { g.usage = id; $$('#wzBody .wz-o').forEach(x => x.classList.toggle('on', x === o)); }
  else { const set = WZ.step === 1 ? g.accents : g.fixes; set[id] = !set[id]; o.classList.toggle('on', set[id]); }
};
$('#wzFoot').onclick = e => {
  const b = e.target.closest('[data-a]'); if (!b || b.disabled) return;
  const a = b.dataset.a;
  if (a === 'close') wzClose();
  else if (a === 'next') { WZ.step++; wzRender(); }
  else if (a === 'back') { WZ.step = Math.max(0, WZ.step - 1); WZ.rec = 'idle'; wzRender(); }
  else if (a === 'start') wzStart();
  else if (a === 'cancelRec') { wzStopPoll(); VC.voiceCaptureCancel().catch(() => {}); WZ.rec = 'idle'; wzRender(); }
  else if (a === 'finish') wzFinish();
  else if (a === 'again') { WZ.step = 4; WZ.rec = 'idle'; WZ.report = null; wzRender(); }
  else if (a === 'apply') wzApply();
  else if (a === 'compare') wzCompare();
};
$('#wzX').onclick = () => wzClose();
function wzStart() {
  WZ.err = null; WZ.clipT = 0;
  VC.voiceCaptureStart().then(() => {
    WZ.rec = 'rec'; WZ.st = { seconds: 0, speechSeconds: 0, levelDb: -120, noiseDb: -120, clipped: false }; wzRender();
    wzStopPoll();
    WZ.poll = setInterval(() => {
      if (WZ.inflight) return; WZ.inflight = true;
      VC.voiceCaptureStatus().then(st => {
        WZ.inflight = false; if (WZ.rec !== 'rec' || !st) return;
        WZ.st = st; wzUpdRec();
        if (fin(st.seconds, 0) >= WZ_MAX) wzFinish();
      }).catch(er => { WZ.inflight = false; if (WZ.rec !== 'rec') return; wzStopPoll(); WZ.rec = 'err'; WZ.err = errText(er); wzRender(); });
    }, 200);
  }).catch(er => { WZ.rec = 'err'; WZ.err = errText(er); wzRender(); });
}
function wzUpdRec() {
  const st = WZ.st || {}, sec = fin(st.seconds, 0), sp = fin(st.speechSeconds, 0), quiet = sec < 3, lv = fin(st.levelDb, -120);
  if (!$('#wzPh')) return;
  $('#wzPh').textContent = quiet ? 'Помолчи 3 секунды' : sp >= WZ_SPEECH ? 'Хватит — жми «Готово»' : 'Читай текст вслух';
  $('#wzPhS').textContent = quiet ? 'Слушаю фон комнаты… ещё ' + Math.max(1, Math.ceil(3 - sec)) + ' с' : sp >= WZ_SPEECH ? 'Речи достаточно. Можно дочитать до конца' : 'Обычным голосом, как в эфире. Дочитал — начни сначала';
  $('#wzRead').classList.toggle('dim', quiet);
  const n = clamp((lv + 60) / 60, 0, 1); $('#wzLvl').firstChild.style.width = (1 - n) * 100 + '%'; $('#wzLvlV').textContent = lv <= -119 ? '—' : dbTxt(lv);
  $('#wzProg').style.width = clamp(sp / WZ_SPEECH, 0, 1) * 100 + '%'; $('#wzProg').classList.toggle('ok', sp >= WZ_MIN);
  $('#wzSp').textContent = Math.floor(sp) + ' / ' + WZ_SPEECH + ' с';
  if (st.clipped) WZ.clipT = performance.now() + 1500;
  $('#wzClip').hidden = performance.now() > WZ.clipT;
  $('#wzTime').textContent = 'Идёт запись: ' + Math.floor(sec) + ' с. «Готово» станет доступно после ' + WZ_MIN + ' с речи, на ' + WZ_MAX + '-й секунде запись закончится сама.' + (Number.isFinite(st.noiseDb) && st.noiseDb > -119 && !quiet ? ' Фон: ' + dbTxt(st.noiseDb) + '.' : '');
  $('#wzDone').disabled = sp < WZ_MIN;
}
function wzFinish() {
  if (WZ.rec !== 'rec') return;
  wzStopPoll(); WZ.rec = 'busy'; wzRender();
  VC.voiceCaptureFinish(wzGoals()).then(r => {
    if (WZ.rec !== 'busy') return;
    WZ.report = r; WZ.rec = 'idle'; WZ.step = 5; wzRender();
  }).catch(er => { if (WZ.rec !== 'busy') return; WZ.rec = 'err'; WZ.err = errText(er); wzRender(); });
}
function wzChart() {
  const cv = $('#wzCv'), r = WZ.report; if (!cv || !r) return;
  const [c, w, h] = fit(cv), hz = Array.isArray(r.gridHz) ? r.gridHz : [];
  const sets = [[r.voiceDb, '#707070', 1.5, null], [r.targetDb, '#818cf8', 1.5, [5, 4]], [r.predictedDb, '#ededed', 2, null]].filter(x => Array.isArray(x[0]) && x[0].length === hz.length && hz.length > 1);
  gridF(c, w, h);
  if (!sets.length) { tag(c, w / 2, h / 2, 'нет данных для графика', '#707070', 'center'); return; }
  let lo = Infinity, hi = -Infinity; sets.forEach(([a]) => a.forEach(v => { if (Number.isFinite(v)) { lo = Math.min(lo, v); hi = Math.max(hi, v); } }));
  lo = Math.floor((lo - 2) / 6) * 6; hi = Math.ceil((hi + 2) / 6) * 6; if (hi - lo < 12) hi = lo + 12;
  const y = v => 10 + (hi - v) / (hi - lo) * (h - 30), ticks = []; for (let v = hi; v >= lo; v -= hi - lo > 36 ? 12 : 6) ticks.push(v);
  gridDb(c, w, ticks, y, ' дБ');
  sets.forEach(([a, col, lw, dash]) => line(c, hz.map((f, i) => [fx(f, w), y(fin(a[i], lo))]), col, lw, dash));
}
function wzApply() {
  const ch = WZ.report && WZ.report.chain; if (!ch) return;
  quietState(); pend.clear(); clearSolo();
  VC.setChain(clone(ch)).then(res => {
    quietState(); chainLoaded(res || ch, 'Под мой голос'); wzClose();
    toast('Готово: настройки подобраны под твой голос');
  }).catch(e => toast(errText(e)));
}
function wzCompare() {
  const ch = WZ.report && WZ.report.chain; if (!ch) return;
  const was = ab;
  slots.A = { chain: fullChain(), name: presetName, dirty };
  slots.B = { chain: clone(ch), name: 'Под мой голос', dirty: true };
  ab = 'B';
  loadSlot(slots.B).then(() => { wzClose(); toast('A — как было, B — подобранное. Переключай A/B вверху и слушай'); }, () => { ab = was; });
}
$('#assistBtn').onclick = wzOpen;
window.addEventListener('resize', () => { if (!$('#wz').hidden && WZ.step === 5) wzChart(); });

// ---------- view switch, A/B, menu ----------
let tT; function toast(t, ms = 3200) { const e = $('#toast'); e.textContent = t; e.hidden = false; clearTimeout(tT); tT = setTimeout(() => e.hidden = true, ms); }
function setView(v) {
  clearSolo();
  $$('#viewSeg button').forEach(x => x.classList.toggle('on', x.dataset.v === v));
  $('#view-simple').hidden = v !== 'simple'; $('#view-detail').hidden = v !== 'detail';
  if (v === 'detail') renderEditor(); else { edCv = null; updMacros(); }
  updTiles();
}
$('#viewSeg').onclick = e => { const b = e.target.closest('button'); if (b) setView(b.dataset.v); };

// A/B: each slot keeps a whole chain and goes to the engine in one set_chain call.
let ab = 'A'; const slots = {};
// set_chain also emits "state"; while we apply a chain ourselves that echo must not rename the preset.
let quietUntil = 0;
const quietState = () => { quietUntil = performance.now() + 800; };
function loadSlot(s) {
  pend.clear(); clearSolo(); quietState();
  const done = () => {
    MODS.forEach(m => mpActive[m.id] = null);
    setPresetName(s.name); setDirty(s.dirty);
    $$('#abSeg button').forEach(x => x.classList.toggle('on', x.dataset.s === ab)); refreshAll(); if (!$('#view-detail').hidden) renderParams();
  };
  // The engine keeps the chain it had: show why and let the caller stay on its slot.
  return VC.setChain(clone(s.chain)).then(ch => { quietState(); applyChain(ch || s.chain); done(); })
    .catch(e => { toast(errText(e)); throw e; });
}
$('#abSeg').onclick = e => {
  const b = e.target.closest('button'); if (!b || b.dataset.s === ab) return;
  const to = b.dataset.s, fresh = !slots[to];
  slots[ab] = { chain: fullChain(), name: presetName, dirty };
  if (fresh) slots[to] = { ...slots[ab], chain: clone(slots[ab].chain) };
  const from = ab; ab = to;
  loadSlot(slots[to]).then(() => toast(fresh ? 'Вариант ' + to + ' — копия, меняй и сравнивай' : 'Вариант ' + to), () => {
    ab = from; if (fresh) delete slots[to];
  });
};
$('#presetBtn').onclick = e => { e.stopPropagation(); const m = $('#presetMenu'); if (m.hidden) buildMenu(); m.hidden = !m.hidden; };
document.addEventListener('click', e => { if (!e.target.closest('.preset')) $('#presetMenu').hidden = true; });
document.addEventListener('keydown', e => { if (e.key === 'Escape') { $('#presetMenu').hidden = true; $('#st').hidden = true; closePicker(); clearSolo(); if (!$('#wz').hidden && WZ.rec !== 'busy') wzClose(); } });

// ---------- one button for the whole rack: everything off, then back on exactly what was on ----------
const ALLOFF_KEY = 'vc.rack.alloff';
let allOffSaved = (() => { try { return JSON.parse(localStorage.getItem(ALLOFF_KEY)) || []; } catch { return []; } })();
const saveAllOff = () => { try { localStorage.setItem(ALLOFF_KEY, JSON.stringify(allOffSaved)); } catch { /* private mode */ } };
function updAllBtn() {
  const anyOn = MODS.some(m => m.on), back = !anyOn && allOffSaved.some(id => M[id]), b = $('#rkAll');
  const html = ICON_POWER + (back ? 'Вернуть ' + allOffSaved.length : 'Выкл. все');
  if (b.innerHTML !== html) b.innerHTML = html;
  b.classList.toggle('back', back); b.disabled = !anyOn && !back;
  b.title = back ? 'Включить снова: ' + allOffSaved.map(id => M[id] ? M[id].name : id).join(', ')
    : anyOn ? 'Выключить все модули. Повторное нажатие включит обратно те, что работали' : 'Все модули выключены';
}
$('#rkAll').onclick = () => {
  const on = MODS.filter(m => m.on);
  if (on.length) {
    allOffSaved = on.map(m => m.id); saveAllOff(); clearSolo();
    on.forEach(m => { m.on = false; sendOn(m.id); });
    edited(); toast('Все модули выключены. «Вернуть» включит ' + on.length);
  } else {
    const ids = allOffSaved.filter(id => M[id]); if (!ids.length) return;
    allOffSaved = []; saveAllOff();
    ids.forEach(id => { M[id].on = true; sendOn(id); });
    edited(); toast('Снова работают: ' + ids.map(id => M[id].name).join(', '));
  }
};

// ---------- undo / redo: whole-chain snapshots; a burst of edits (one knob drag) is one step ----------
const HS = { undo: [], redo: [], cur: null, t: 0, busy: false, max: 60 };
const histSnap = () => ({ chain: fullChain(), name: presetName, dirty, rack: [...rackRemoved].sort() });
const histKey = s => JSON.stringify([s.chain, s.rack]);
function histMark() {
  if (!HS.cur || HS.busy) return;
  clearTimeout(HS.t); HS.t = setTimeout(histCommit, 400);
}
function histCommit() {
  clearTimeout(HS.t); HS.t = 0;
  if (!HS.cur || HS.busy) return;
  const s = histSnap();
  // Only the sound and the rack make a step; a new preset name alone does not.
  if (histKey(s) !== histKey(HS.cur)) { HS.undo.push(HS.cur); if (HS.undo.length > HS.max) HS.undo.shift(); HS.redo = []; }
  HS.cur = s; updHist();
}
function histReset() { clearTimeout(HS.t); HS.t = 0; HS.undo = []; HS.redo = []; HS.cur = histSnap(); updHist(); }
function updHist() { $('#undoBtn').disabled = !HS.undo.length; $('#redoBtn').disabled = !HS.redo.length; }
function setRack(ids) { rackRemoved.clear(); ids.forEach(id => rackRemoved.add(id)); saveRack(); }
function histGo(back) {
  if (HS.busy || !HS.cur) return;
  if (HS.t) histCommit();
  const from = back ? HS.undo : HS.redo, to = back ? HS.redo : HS.undo;
  if (!from.length) { toast(back ? 'Отменять нечего' : 'Повторять нечего'); return; }
  const s = from.pop(), was = HS.cur;
  to.push(was); HS.busy = true; updHist();
  pend.clear(); clearSolo(); quietState(); setRack(s.rack);
  VC.setChain(clone(s.chain)).then(ch => {
    quietState(); applyChain(ch || s.chain); MODS.forEach(m => mpActive[m.id] = null);
    setPresetName(s.name); setDirty(s.dirty); rebuildChain(); refreshAll();
    if (!$('#view-detail').hidden) renderEditor();
    HS.cur = histSnap(); HS.busy = false; updHist();
    toast(back ? 'Отменено' : 'Повторено');
  }).catch(e => {
    to.pop(); from.push(s); setRack(was.rack); rebuildChain(); HS.busy = false; updHist(); toast(errText(e));
  });
}
$('#undoBtn').onclick = () => histGo(true);
$('#redoBtn').onclick = () => histGo(false);
// By key position, so Ctrl+Z works in the Russian layout too. Text fields keep their own undo.
document.addEventListener('keydown', e => {
  if (!(e.ctrlKey || e.metaKey) || e.altKey || (e.code !== 'KeyZ' && e.code !== 'KeyY')) return;
  const t = e.target;
  if (t && t.matches && t.matches('textarea, [contenteditable="true"], input:not([type=range]):not([type=checkbox]):not([type=file])')) return;
  if (!$('#wz').hidden || !$('#fs').hidden) return;
  e.preventDefault();
  histGo(e.code === 'KeyZ' && !e.shiftKey);
});

// ---------- start-up and hotkeys (Settings → Запуск и клавиши) ----------
const APP = { autostart: false, startMinimized: true, hotkeys: { muteCable: 'Ctrl+Alt+M', bypass: 'Ctrl+Alt+B' } };
function updAppOpts() {
  $('#optAuto').classList.toggle('on', APP.autostart);
  $('#optMin').classList.toggle('on', APP.startMinimized); $('#optMin').disabled = !APP.autostart;
  $('#hkMute').textContent = APP.hotkeys.muteCable || '—'; $('#hkByp').textContent = APP.hotkeys.bypass || '—';
  const fa = $('#fsAuto'); if (fa) fa.classList.toggle('on', APP.autostart);
}
function saveAppOpts(next) {
  const prev = { ...APP }; Object.assign(APP, next); updAppOpts();
  return VC.setAppSettings(APP.autostart, APP.startMinimized, APP.hotkeys)
    .catch(e => { Object.assign(APP, prev); updAppOpts(); toast(errText(e)); throw e; });
}
const toggleAutostart = () => saveAppOpts({ autostart: !APP.autostart })
  .then(() => toast(APP.autostart ? 'VoiceChain будет запускаться вместе с Windows' + (APP.startMinimized ? ' и сразу уходить в трей' : '') : 'Автозапуск выключен'), () => {});
$('#optAuto').onclick = toggleAutostart;
$('#optMin').onclick = () => saveAppOpts({ startMinimized: !APP.startMinimized }).catch(() => {});
$('#setupAgain').onclick = () => { $('#st').hidden = true; fsOpen(); };

// ---------- preset files (Settings → Импорт и экспорт) ----------
function exportPresets(current) {
  flush().then(() => VC.exportPresets(current)).then(path => toast('Сохранено в «Загрузки»: ' + String(path).split(/[\\/]/).pop())).catch(e => toast(errText(e)));
}
$('#expCur').onclick = () => exportPresets(presetName || 'Мои настройки');
$('#expAll').onclick = () => exportPresets(null);
$('#impBtn').onclick = () => { $('#impFile').value = ''; $('#impFile').click(); };
$('#impFile').onchange = async e => {
  const f = e.target.files && e.target.files[0]; if (!f) return;
  if (f.size > 2e6) { showImport(null, 'Файл слишком большой — это не пресеты'); return; }
  try {
    const rep = await VC.importPresets(await f.text());
    await reloadPresetLists(rep.scopes || []);
    showImport(rep);
  } catch (er) { showImport(null, errText(er)); }
};
async function reloadPresetLists(scopes) {
  await Promise.all(scopes.map(sc => VC.listPresets(sc).then(l => {
    if (sc === 'chain') { chainPresets = l || []; buildMenu(); buildChips(); } else MPL[sc] = l || [];
  }).catch(() => {})));
  if (!$('#view-detail').hidden && scopes.includes(selMod)) renderParams();
}
function showImport(rep, err) {
  const box = $('#impRep'); box.hidden = false;
  if (err) { box.innerHTML = '<b>Не получилось.</b> ' + esc(err); toast(err); return; }
  const n = rep.added.length, bad = rep.rejected || [];
  let h = n ? `<b>Добавлено: ${n}</b> — ${rep.added.map(esc).join(', ')}` : '<b>Новых пресетов нет</b>';
  if (rep.same) h += `<br>Уже были: ${rep.same}`;
  if (bad.length) h += `<br>Пропущено: ${bad.length}<ul>${bad.map(r => '<li>' + esc(r) + '</li>').join('')}</ul>`;
  box.innerHTML = h;
  toast(n ? 'Импортировано пресетов: ' + n + (rep.scopes.includes('chain') ? '. Цепочки — в меню «Пресет»' : '') : rep.same ? 'Эти пресеты уже есть' : 'Ничего не импортировано');
}

// ---------- first-run setup: microphone, headphones, the cable, a starting sound ----------
const FS_STEPS = ['Микрофон', 'Наушники', 'Discord и OBS', 'Звучание'];
const FS = { step: 0 };
function fsOpen() { FS.step = 0; $('#fs').hidden = false; fsRender(); loadDevices(); }
function fsClose(done) {
  $('#fs').hidden = true;
  VC.finishSetup().catch(() => {});
  if (!done) toast('Пройти настройку заново: Настройки → Запуск и клавиши');
}
const FS_APPS = [['Discord', 'Настройки → Голос и видео → Устройство ввода'], ['OBS', 'Источники → Захват входного аудио'], ['Zoom', 'Настройки → Звук → Микрофон'], ['Telegram', 'Настройки → Звук и камера → Микрофон']];
function fsRender() {
  if ($('#fs').hidden) return;
  const s = FS.step;
  $('#fsSteps').innerHTML = FS_STEPS.map((n, i) => `<i class="${i < s ? 'done' : i === s ? 'on' : ''}" title="${esc(n)}"></i>`).join('');
  $('#fsStep').textContent = 'Шаг ' + (s + 1) + ' из ' + FS_STEPS.length + ' · ' + FS_STEPS[s];
  let h;
  if (s === 0) {
    h = `<div class="wz-q">Какой микрофон?</div><p class="wz-sub">Скажи что-нибудь — полоска должна двигаться. Если едва шевелится, прибавь усиление; если доходит до красного — убавь.</p>
      <div class="fs-sel"><select class="dd" id="fsIn">${$('#inDev').innerHTML}</select><div class="meter" id="fsMeter"><i></i><b></b></div>
      <div class="row"><label>Усиление</label><input type="range" id="fsGain" min="-12" max="24" step="0.5" value="${ST.inputGainDb}"><span class="rv" id="fsGainV"></span></div></div>`;
  } else if (s === 1) {
    h = `<div class="wz-q">Где слушать себя?</div><p class="wz-sub">Лучше в наушниках: из колонок микрофон услышит сам себя, и в Discord пойдёт эхо.</p>
      <div class="fs-sel"><select class="dd" id="fsHp">${$('#hpDev').innerHTML}</select><div class="meter" id="fsHpMeter"><i></i><b></b></div></div>
      <div class="fs-line"><button class="sw${ST.monitorEnabled ? ' on' : ''}" id="fsMon"></button>Слышать себя в наушниках</div>`;
  } else if (s === 2) {
    const cb = DEV.cable || (DEV.outputs || []).find(d => d.id === ST.cableId);
    h = '<div class="wz-q">Discord, OBS и другие программы</div>' + (cb
      ? `<p class="wz-sub">Обработанный голос уходит в виртуальный кабель. В нужной программе выбери его как микрофон — <code>CABLE Output</code>.</p>
        <div class="fs-ok"><i></i><div><b>Кабель найден:</b> ${esc(cb.name)}</div></div>
        <div class="fs-apps">${FS_APPS.map(([n, p]) => `<div><b>${esc(n)}</b>${esc(p)} → <code>CABLE Output</code></div>`).join('')}</div>`
      : `<p class="wz-sub">Чтобы Discord и OBS слышали обработанный голос, нужен бесплатный виртуальный кабель. Без него голос будет только в наушниках.</p>
        <ol class="steps"><li>Скачай <b>VB-Audio Virtual Cable</b> с сайта vb-audio.com</li><li>Распакуй и запусти <b>VBCABLE_Setup_x64</b> от администратора</li><li>Перезагрузи компьютер и нажми «Проверить снова»</li></ol>
        <div class="acts"><button class="btn sm" data-a="recheck">Проверить снова</button></div>
        <p class="note dim">Можно пропустить и поставить позже: Настройки → Устройства.</p>`);
  } else {
    const list = chainPresets.filter(p => p.builtin);
    h = `<div class="wz-q">С чего начать?</div><p class="wz-sub">Готовая настройка включается сразу — слушай в наушниках. Потом её можно подправить или подобрать под свой голос.</p>
      <div class="wz-opts">${list.map(p => `<button class="wz-o${p.name === presetName && !dirty ? ' on' : ''}" data-n="${esc(p.name)}"><i class="ck"></i><b>${esc(p.name)}</b><span>${esc(p.description || '')}</span></button>`).join('')}</div>
      <div class="fs-line"><button class="sw${APP.autostart ? ' on' : ''}" id="fsAuto"></button>Запускать вместе с Windows и сразу прятаться в трей</div>`;
  }
  $('#fsBody').innerHTML = h;
  $('#fsFoot').innerHTML = '<button class="linkbtn" data-a="skip">Пропустить настройку</button><span class="grow"></span>' + (s > 0 ? '<button class="btn" data-a="back">Назад</button>' : '')
    + (s < FS_STEPS.length - 1 ? '<button class="btn primary" data-a="next">Дальше</button>' : '<button class="btn" data-a="match">Подобрать под мой голос</button><button class="btn primary" data-a="done">Готово</button>');
  const pick = (id, real) => { const el = $(id); if (el) { el.value = $(real).value; el.onchange = () => { $(real).value = el.value; $(real).dispatchEvent(new Event('change')); }; } };
  pick('#fsIn', '#inDev'); pick('#fsHp', '#hpDev');
  const g = $('#fsGain');
  if (g) {
    paintSlider(g, 'fsGainV');
    g.oninput = () => { const ig = $('#inGain'); ig.value = g.value; ig.dispatchEvent(new Event('input')); paintSlider(g, 'fsGainV'); };
  }
  const mon = $('#fsMon'); if (mon) mon.onclick = () => { $('#hpOn').click(); mon.classList.toggle('on', ST.monitorEnabled); };
  const au = $('#fsAuto'); if (au) au.onclick = () => saveAppOpts({ autostart: !APP.autostart, startMinimized: true }).catch(() => {});
}
$('#fsBody').onclick = e => {
  const o = e.target.closest('.wz-o');
  if (o) { $$('#fsBody .wz-o').forEach(x => x.classList.toggle('on', x === o)); loadChainPreset(o.dataset.n); return; }
  const b = e.target.closest('[data-a="recheck"]');
  if (b) loadDevices().then(() => toast(DEV.cable ? 'Кабель найден: ' + DEV.cable.name : 'Кабель пока не найден'));
};
$('#fsFoot').onclick = e => {
  const b = e.target.closest('[data-a]'); if (!b) return;
  const a = b.dataset.a;
  if (a === 'next') { FS.step = Math.min(FS_STEPS.length - 1, FS.step + 1); fsRender(); }
  else if (a === 'back') { FS.step = Math.max(0, FS.step - 1); fsRender(); }
  else if (a === 'skip') fsClose(false);
  else if (a === 'done') { fsClose(true); toast('Готово! Голос обрабатывается — проверь себя в наушниках'); }
  else if (a === 'match') { fsClose(true); wzOpen(); }
};
$('#fsX').onclick = () => fsClose(false);

// ---------- init ----------
buildMacros(); buildChain(); setPresetName(''); paintSliders(); updLatency();
$('#sbDemo').hidden = VC.available !== false;

async function init() {
  const [settings, controls, presets] = await Promise.all([
    VC.getSettings().catch(e => { toast(errText(e)); return null; }),
    VC.getControls().catch(() => null),
    VC.listPresets('chain').catch(() => []),
  ]);
  if (settings) {
    Object.keys(ST).forEach(k => { if (settings[k] !== undefined) ST[k] = settings[k]; });
    applyChain(settings.chain);
    setPresetName(settings.chainPreset); setDirty(false);
    APP.autostart = !!settings.autostart; APP.startMinimized = settings.startMinimized !== false;
    if (settings.hotkeys) APP.hotkeys = settings.hotkeys;
  }
  updAppOpts();
  const state = await VC.getState().catch(() => null);
  if (state) applyChain(state);
  // First start with the rack: only the modules that are on are in the list, the rest wait in «Добавить модуль».
  if (localStorage.getItem(RACK_KEY) === null) { MODS.forEach(m => { if (!m.on) rackRemoved.add(m.id); }); saveRack(); }
  rackReady = true; rebuildChain();
  chainPresets = presets || [];
  buildChips(); buildMenu();
  applyControls(controls);
  paintSliders(); updOutputs(); updHpSrc(); refreshAll();
  await Promise.all(MODS.map(m => VC.listPresets(m.id).then(l => { MPL[m.id] = l || []; }).catch(() => { MPL[m.id] = []; })));
  if (!$('#view-detail').hidden) renderParams();
  histReset();
  await loadDevices();
  await refreshStatus();
  if (settings && settings.setupDone === false) fsOpen();
  // What went wrong while starting (settings partly reset, a busy shortcut…): also in VoiceChain.log.
  const issues = await VC.takeIssues().catch(() => []);
  if (issues && issues.length) toast(issues.join(' · '), 10000);
}

VC.onMeters(onMeters);
VC.onEngine(st => { showEngine(st); if (st && st.running) loadAsio(); });
VC.onWarning(msg => toast(String(msg)));
VC.onControls(c => { if (holding) return; applyControls(c); });
VC.onState(ch => { if (performance.now() < quietUntil) return; pend.clear(); clearSolo(); applyChain(ch); MODS.forEach(m => mpActive[m.id] = null); VC.getSettings().then(s => { setPresetName(s.chainPreset); setDirty(!s.chainPreset); refreshAll(); }).catch(() => refreshAll()); if (!$('#view-detail').hidden) renderParams(); });
VC.onDevices(() => loadDevices());
init().catch(e => toast(errText(e)));

// ---------- render loop (setInterval: the webview may not run rAF while hidden) ----------
let last = performance.now(), fr = 0;
setInterval(() => {
  const now = performance.now(), dt = Math.min(0.1, (now - last) / 1000); last = now; smooth(dt);
  const fresh = S.m && now - S.lastMeters < 1500;
  setMeter('#mIn', fresh ? S.inL : -120, 'in', dt);
  setMeter('#mHp', fresh && ST.monitorEnabled ? S.hpL : -120, 'hp', dt);
  setMeter('#mCb', fresh && ST.cableEnabled && !C.cableMuted ? S.cbL : -120, 'cb', dt);
  $('#clip').classList.toggle('on', S.clipT > 0);
  if (!$('#fs').hidden) {
    if ($('#fsMeter')) setMeter('#fsMeter', fresh ? S.inL : -120, 'fsIn', dt);
    if ($('#fsHpMeter')) setMeter('#fsHpMeter', fresh && ST.monitorEnabled ? S.hpL : -120, 'fsHp', dt);
  }
  if (!$('#view-simple').hidden) { if (WF.mode === 'spec') drawMain(); else updBypBadge(); updMacroAct(); }
  else if (edCv) { const [c, w, h] = fit(edCv); VIZ[selMod].draw(c, w, h); }
  updTileAct();
  if (++fr % 15 === 0) { updStatusBar(); updLatency(); }
}, 33);
})();
