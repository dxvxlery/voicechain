//! The window. One view (`Ui`) holds everything the old web page held; it edits the chain
//! through `Core` synchronously and redraws ~30 times a second while it is open.

pub mod editor;
pub mod first_run;
pub mod live;
pub mod model;
pub mod paint;
pub mod settings;
pub mod side;
pub mod simple;
pub mod theme;
pub mod viz;
pub mod widgets;
pub mod wizard;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    deferred, div, anchored, prelude::*, px, App, Bounds, Context, FocusHandle, FontWeight, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, SharedString, Stateful, Window,
};
use serde_json::{json, Value};
use voicechain_chainstate::session::{AllToggle, Session};
use voicechain_chainstate::ChainState;
use voicechain_engine::AsioInfo;

use crate::core::presets::PresetInfo;
use crate::core::settings::{Mode, Settings};
use crate::core::{AudioConfig, Control, Core, DeviceList, Event, CABLE_GAIN_DB, INPUT_GAIN_DB, MONITOR_GAIN_DB};
use live::Live;
use model::*;
use theme::*;
use widgets::*;

pub type Geo = Rc<RefCell<HashMap<SharedString, Bounds<Pixels>>>>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SetTab {
    Dev,
    Lat,
    Gen,
    Pre,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Modal {
    Settings(SetTab),
    Picker(Option<&'static str>),
    Wizard,
    FirstRun,
}

pub enum Drag {
    Knob { t: Target, y0: f64, n0: f64 },
    Slider { t: Target, x: f64, w: f64 },
    Viz(viz::VDrag),
}

pub struct Ui {
    pub core: Arc<Core>,
    pub focus: FocusHandle,
    pub geo: Geo,
    /// The chain being edited and its rack, history, A/B and solo.
    pub s: Session,
    /// What the window reads from `s.chain()`, rebuilt when it changes.
    pub m: Rc<Model>,
    m_rev: u64,
    loads: u64,
    pub sel: &'static str,
    pub detail: bool,
    pub live: Rc<RefCell<Live>>,
    last_frame: Instant,
    frame: u64,
    pub st: Settings,
    pub devs: DeviceList,
    pub asio: Option<AsioInfo>,
    pub running: bool,
    pub engine_msg: Option<String>,
    pub restarting: bool,
    pub bypass: bool,
    pub muted: bool,
    pub holding: bool,
    pub chain_presets: Vec<PresetInfo>,
    pub mpl: HashMap<&'static str, Vec<PresetInfo>>,
    pub chip_group: Option<String>,
    chip_for: Option<String>,
    pub menu_open: bool,
    pub open_dd: Option<String>,
    pub name_edit: Option<NameEdit>,
    pub spec_wf: bool,
    pub wf_after: bool,
    pub modal: Option<Modal>,
    pub toast: Option<(String, Instant)>,
    pub drag: Option<Drag>,
    pub xr_hide_until: Option<Instant>,
    pub cable_manual: bool,
    /// Macro knob values while they are being turned (the chain may read back differently).
    pub macro_v: [Option<f64>; 6],
    pub viz: viz::VizState,
    pub viz_geo: viz::GeoCell,
    pub wf_cache: simple::WfCache,
    pub wz: wizard::Wz,
    pub fs_step: usize,
    pub imp_report: Option<Result<crate::core::presets::ImportReport, String>>,
    pub refm: editor::RefState,
    /// Meter positions (level, held peak): input, headphones, cable, first-run input, first-run headphones.
    pub mtr: [(f64, f64); 5],
    window_open: bool,
}

impl Ui {
    pub fn new(core: Arc<Core>, cx: &mut Context<Self>) -> Self {
        let st = core.settings.get();
        let session = Session::new(&*core, st.chain.clone(), st.chain_preset.clone(), st.rack_removed.clone(), st.all_off.clone());
        let m = Rc::new(Model::new(session.chain().clone()));
        let chain_presets = crate::core::presets::list("chain").unwrap_or_default();
        let mut mpl = HashMap::new();
        for spec in MODS.iter() {
            mpl.insert(spec.id, crate::core::presets::list(spec.id).unwrap_or_default());
        }
        let mut ui = Self {
            focus: cx.focus_handle(),
            geo: Rc::new(RefCell::new(HashMap::new())),
            m_rev: session.rev(),
            loads: session.loads(),
            s: session,
            sel: "nr",
            detail: false,
            live: Rc::new(RefCell::new(Live::new())),
            last_frame: Instant::now(),
            frame: 0,
            devs: DeviceList::default(),
            asio: None,
            running: false,
            engine_msg: None,
            restarting: false,
            bypass: core.bypass(),
            muted: core.cable_muted(),
            holding: false,
            chain_presets,
            mpl,
            chip_group: None,
            chip_for: None,
            menu_open: false,
            open_dd: None,
            name_edit: None,
            spec_wf: false,
            wf_after: false,
            modal: None,
            toast: None,
            drag: None,
            xr_hide_until: None,
            cable_manual: false,
            macro_v: [None; 6],
            viz: viz::VizState::default(),
            viz_geo: Default::default(),
            wf_cache: Default::default(),
            wz: wizard::Wz::default(),
            fs_step: 0,
            imp_report: None,
            refm: editor::RefState::default(),
            mtr: [(0.0, 0.0); 5],
            window_open: false,
            m,
            st,
            core,
        };
        ui.engine_status();
        ui.load_devices();
        if !ui.st.setup_done {
            ui.modal = Some(Modal::FirstRun);
        }
        let bad = spec_mismatches();
        for e in &bad {
            crate::core::settings::log(&format!("ui: {e}"));
        }
        debug_assert!(bad.is_empty(), "the window's tables do not match the chain: {bad:?}");
        let issues = ui.core.settings.take_issues();
        if !issues.is_empty() {
            ui.toast_for(issues.join(" · "), 10.0);
        }
        ui
    }

    // ---------- window life ----------

    pub fn on_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window_open = true;
        self.core.visible.store(true, Ordering::Relaxed);
        self.resync();
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn on_close(&mut self) {
        self.window_open = false;
        self.core.visible.store(false, Ordering::Relaxed);
        self.drag = None;
        self.name_edit = None;
        self.menu_open = false;
        self.open_dd = None;
        if self.holding {
            self.holding = false;
            self.core.set_control(Control::MonitorAudition(false));
        }
        self.clear_solo();
        if self.modal == Some(Modal::Wizard) {
            wizard::cancel(self);
        }
        self.refm.stop_rec(&self.core);
        self.geo.borrow_mut().clear();
        *self.live.borrow_mut() = Live::new();
    }

    /// Picks up what changed while the window was closed.
    fn resync(&mut self) {
        self.st = self.core.settings.get();
        let (chain, preset) = (self.st.chain.clone(), self.st.chain_preset.clone());
        self.s.resync(&*self.core, chain, preset);
        self.sync();
        self.bypass = self.core.bypass();
        self.muted = self.core.cable_muted();
        self.engine_status();
    }

    // ---------- the loop ----------

    /// Engine and app events; called whether the window is open or not.
    pub fn on_events(&mut self, events: &[Event], cx: &mut Context<Self>) {
        for e in events {
            match e {
                Event::Engine(st) => {
                    self.running = st.running;
                    self.engine_msg = st.message.clone();
                    self.restarting = false;
                    if st.running {
                        self.asio = self.core.asio_info();
                    }
                }
                Event::Devices => self.load_devices(),
                Event::Warning(t) => self.toast(t.clone()),
                Event::State => {
                    let st = self.core.settings.get();
                    self.s.replaced_outside(&*self.core, st.chain, st.chain_preset, Instant::now());
                    self.sync();
                }
                Event::Controls => {
                    if !self.holding {
                        self.bypass = self.core.bypass();
                        self.muted = self.core.cable_muted();
                    }
                }
                Event::Presets => {
                    self.chain_presets = crate::core::presets::list("chain").unwrap_or_default();
                    if let Some(p) = self.core.settings.get().chain_preset {
                        self.s.named(p);
                    }
                }
            }
        }
        if !events.is_empty() {
            cx.notify();
        }
    }

    /// One frame while the window is open.
    pub fn tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f64().min(0.1);
        self.last_frame = now;
        self.frame += 1;
        {
            let d = crate::core::lk(&self.core.live).clone();
            let mut l = self.live.borrow_mut();
            let (hp_on, cb_on, raw) = (self.st.monitor_enabled, self.st.cable_enabled && !self.muted, self.st.monitor_raw);
            l.push(&d, |m| if hp_on && !raw { m.monitor_peak_db as f64 } else if cb_on { m.cable_peak_db as f64 } else { m.monitor_peak_db as f64 });
            l.smooth(dt);
            let fresh = l.fresh;
            let (i, h, cb) = (if fresh { l.in_l } else { -120.0 }, if fresh && hp_on { l.hp_l } else { -120.0 }, if fresh && cb_on { l.cb_l } else { -120.0 });
            self.mtr = [l.meter(0, i, dt), l.meter(1, h, dt), l.meter(2, cb, dt), l.meter(3, i, dt), l.meter(4, h, dt)];
        }
        self.s.tick(now);
        if let Some((_, until)) = &self.toast
            && now >= *until
        {
            self.toast = None;
        }
        if self.modal == Some(Modal::Wizard) {
            wizard::poll(self);
        }
        self.refm.poll(&self.core, now);
        if self.refm.take_dirty() {
            let chain = self.core.chain();
            self.s.edited_outside(&*self.core, chain, "refeq", now);
            self.sync();
        }
        cx.notify();
    }

    // ---------- status ----------

    fn engine_status(&mut self) {
        let st = self.core.audio.status();
        self.running = st.running;
        self.engine_msg = st.message;
        if self.running {
            self.asio = self.core.asio_info();
        }
    }

    pub fn load_devices(&mut self) {
        match self.core.list_devices() {
            Ok(d) => self.devs = d,
            Err(e) => self.toast(format!("Не удалось получить список устройств: {e}")),
        }
        self.asio = self.core.asio_info();
    }

    pub fn toast(&mut self, t: impl Into<String>) {
        self.toast_for(t, 3.2);
    }

    pub fn toast_for(&mut self, t: impl Into<String>, secs: f64) {
        self.toast = Some((t.into(), Instant::now() + Duration::from_secs_f64(secs)));
    }

    // ---------- the chain (its rules live in `Session`) ----------

    /// Rebuilds what the window reads from the chain once the session changed it.
    fn sync(&mut self) {
        if self.m_rev != self.s.rev() {
            self.m_rev = self.s.rev();
            self.m = Rc::new(Model::new(self.s.chain().clone()));
        }
        if self.loads != self.s.loads() {
            self.loads = self.s.loads();
            self.macro_v = [None; 6];
        }
    }

    /// Runs one session call against the app's store; an error becomes a toast.
    fn ses<T>(&mut self, f: impl FnOnce(&mut Session, &Core, Instant) -> Result<T, String>) -> Option<T> {
        let r = f(&mut self.s, &self.core, Instant::now());
        self.sync();
        r.map_err(|e| self.toast(e)).ok()
    }

    /// The rate the engine runs at (48 kHz until it reports one).
    pub fn rate(&self) -> f64 {
        let r = self.live.borrow().sr;
        if r > 1000.0 { r } else { 48_000.0 }
    }

    pub fn in_rack(&self, id: &str) -> bool {
        self.s.in_rack(id)
    }

    /// Edits the chain; `module` is the module edited (its preset chip is no longer active).
    pub fn edit(&mut self, module: Option<&'static str>, f: impl FnOnce(&mut ChainState) -> Result<(), String>) {
        self.ses(|s, c, now| s.edit(c, module, now, f));
    }

    pub fn set_param(&mut self, id: &'static str, key: &str, v: Value) {
        let k = key.to_string();
        self.edit(Some(id), move |c| c.set_param(id, &k, &v));
    }

    pub fn set_on(&mut self, id: &'static str, on: bool) {
        self.edit(Some(id), |c| c.set_enabled(id, on));
    }

    pub fn set_post_tone(&mut self, want: bool) {
        self.ses(|s, c, now| s.set_post_tone(c, want, now));
    }

    pub fn load_chain_preset(&mut self, name: &str) {
        if self.ses(|s, c, now| s.load_chain_preset(c, name, now)).is_some() {
            self.toast(format!("Пресет «{name}»"));
        }
    }

    pub fn save_chain_preset(&mut self, name: &str) {
        match self.core.save_preset("chain", name) {
            Ok(list) => {
                self.chain_presets = list;
                self.s.saved_chain_preset(name);
                self.toast(format!("Сохранено как «{}»", name.trim()));
            }
            Err(e) => self.toast(e),
        }
    }

    pub fn load_module_preset(&mut self, id: &'static str, name: &str) {
        if self.ses(|s, c, now| s.load_module_preset(c, id, name, now)).is_some() {
            self.toast(format!("{}: «{name}»", spec(id).name));
        }
    }

    pub fn save_module_preset(&mut self, id: &'static str, name: &str) {
        match self.core.save_preset(id, name) {
            Ok(list) => {
                self.mpl.insert(id, list);
                self.s.saved_module_preset(id, name);
                self.toast(format!("Сохранено: «{}»", name.trim()));
            }
            Err(e) => self.toast(e),
        }
    }

    pub fn preset_label(&self) -> String {
        self.s.preset().map(String::from).unwrap_or_else(|| "Свои настройки".into())
    }

    // ---------- solo ----------

    pub fn set_solo(&mut self, id: &'static str, band: Option<usize>) {
        self.ses(|s, c, _| s.set_solo(c, id, band));
    }

    /// Alt + hold on a graph: that band alone while the button is down.
    pub fn hold_solo(&mut self, id: &'static str, band: usize) {
        self.ses(|s, c, _| s.hold_solo(c, id, band));
    }

    pub fn release_solo(&mut self, id: &'static str) {
        self.ses(|s, c, _| s.release_solo(c, id));
    }

    pub fn unsolo(&mut self, id: &str) {
        self.s.unsolo(&*self.core, id);
    }

    pub fn clear_solo(&mut self) {
        self.s.clear_solo(&*self.core);
    }

    // ---------- rack ----------

    pub fn select_module(&mut self, id: &'static str) {
        if self.sel != id {
            self.clear_solo();
        }
        self.sel = id;
        self.detail = true;
    }

    pub fn remove_module(&mut self, id: &'static str) {
        if self.ses(|s, c, now| s.remove_module(c, id, now)).is_none() {
            return;
        }
        if self.sel == id {
            let next = chain_rows(&self.m).into_iter().flat_map(|r| r.ids).find(|x| *x != id && self.in_rack(x));
            if let Some(n) = next {
                self.clear_solo();
                self.sel = n;
            }
        }
        self.toast(format!("{} убран из цепочки. Вернуть — «Добавить модуль»", spec(id).name));
    }

    pub fn add_module(&mut self, id: &'static str) {
        self.modal = None;
        self.ses(|s, c, now| s.add_module(c, id, now));
        self.select_module(id);
    }

    pub fn all_toggle(&mut self) {
        match self.ses(|s, c, now| s.all_toggle(c, now)) {
            Some(AllToggle::Off(n)) => self.toast(format!("Все модули выключены. «Вернуть» включит {n}")),
            Some(AllToggle::On(ids)) => self.toast(format!("Снова работают: {}", ids.iter().map(|id| spec(id).name).collect::<Vec<_>>().join(", "))),
            _ => {}
        }
    }

    // ---------- undo / redo ----------

    pub fn can_undo(&self) -> bool {
        self.s.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.s.can_redo()
    }

    pub fn hist_go(&mut self, back: bool) {
        match self.ses(|s, c, _| s.step(c, back)) {
            Some(true) => self.toast(if back { "Отменено" } else { "Повторено" }),
            Some(false) => self.toast(if back { "Отменять нечего" } else { "Повторять нечего" }),
            None => {}
        }
    }

    // ---------- A/B ----------

    pub fn switch_ab(&mut self, to_b: bool) {
        if let Some(Some(fresh)) = self.ses(|s, c, now| s.switch_ab(c, to_b, now)) {
            let n = if to_b { "B" } else { "A" };
            self.toast(if fresh { format!("Вариант {n} — копия, меняй и сравнивай") } else { format!("Вариант {n}") });
        }
    }

    // ---------- applying a whole chain (wizard) ----------

    pub fn apply_chain(&mut self, chain: ChainState, name: Option<String>, dirty: bool) -> bool {
        self.ses(|s, c, now| s.apply(c, chain, name, dirty, now)).is_some()
    }

    /// The current chain becomes A, `chain` becomes B and plays.
    pub fn compare_in_b(&mut self, chain: ChainState, name: Option<String>) -> bool {
        self.ses(|s, c, now| s.compare_in_b(c, chain, name, now)).is_some()
    }

    // ---------- audio settings ----------

    pub fn audio_cfg(&self) -> AudioConfig {
        AudioConfig::from_settings(&self.st)
    }

    pub fn apply_audio(&mut self, cfg: AudioConfig) {
        self.restarting = true;
        self.asio = None;
        if let Err(e) = self.core.set_audio(cfg) {
            self.running = false;
            self.engine_msg = Some(e);
            self.restarting = false;
        } else {
            self.engine_status();
            self.restarting = false;
        }
        self.st = self.core.settings.get();
        self.live.borrow_mut().xr_times.clear();
    }

    pub fn set_ctl(&mut self, c: Control) {
        let c = c.clamped();
        self.core.set_control(c);
        match c {
            Control::MonitorEnabled(v) => self.st.monitor_enabled = v,
            Control::MonitorRaw(v) => self.st.monitor_raw = v,
            Control::CableEnabled(v) => self.st.cable_enabled = v,
            Control::CableMuted(v) => self.muted = v,
            Control::Bypass(v) => self.bypass = v,
            Control::InputGainDb(v) => self.st.input_gain_db = v,
            Control::MonitorGainDb(v) => self.st.monitor_gain_db = v,
            Control::CableGainDb(v) => self.st.cable_gain_db = v,
            Control::MonitorAudition(_) => {}
        }
    }

    pub fn is_asio(&self) -> bool {
        self.st.mode == Mode::Asio && self.st.asio_driver.is_some()
    }

    pub fn asio_live(&self) -> Option<&AsioInfo> {
        if !self.is_asio() || !self.running {
            return None;
        }
        self.asio.as_ref().filter(|a| Some(&a.driver) == self.st.asio_driver.as_ref())
    }

    pub fn cable_missing(&self) -> bool {
        self.devs.cable.is_none() && self.st.cable_id.is_none() && !self.cable_manual
    }

    /// (input, processing, output) latency in ms while the engine runs.
    pub fn latency(&self) -> Option<(f64, f64, f64)> {
        let l = self.live.borrow();
        if !self.running || !l.fresh {
            return None;
        }
        let f = |v: f32| live::fin(v as f64, 0.0);
        Some((f(l.m.latency_in_ms), f(l.m.latency_process_ms), f(l.m.latency_out_ms)))
    }

    // ---------- knob / slider targets ----------

    pub fn tinfo(&self, t: Target) -> TInfo {
        let p = |log, lo, hi, v, def: f64, bipolar| TInfo { v, lo, hi, log, def, bipolar, step: 0.0 };
        match t {
            Target::Param(id, key) => {
                let (lo, hi) = range(id, key);
                let ps = pspec(id, key);
                let log = ps.is_some_and(|s| s.log);
                let bip = ps.is_some_and(|s| s.bipolar);
                p(log, lo, hi, self.m.v(id, key), default_of(id, key).as_f64().unwrap_or(lo), bip)
            }
            Target::Band(id, i, key) => {
                let (lo, hi) = band_range(id, key);
                let ps = band_spec(id).iter().find(|s| s.key == key);
                let log = ps.is_some_and(|s| s.log);
                let bip = ps.is_some_and(|s| s.bipolar);
                let def = tables().defaults.get(id).and_then(|m| m.get("bands")).and_then(|b| b.get(i)).and_then(|b| b.get(key)).and_then(Value::as_f64).unwrap_or(lo);
                p(log, lo, hi, self.m.bv(id, i, key), def, bip)
            }
            Target::Macro(i) => {
                let mc = &MACROS[i];
                p(false, mc.min, mc.max, self.macro_v[i].unwrap_or_else(|| macro_read(&self.m, i)), mc.def, mc.bipolar)
            }
            Target::InGain => TInfo { step: 0.5, ..p(false, INPUT_GAIN_DB.0 as f64, INPUT_GAIN_DB.1 as f64, self.st.input_gain_db as f64, 0.0, false) },
            Target::HpVol => TInfo { step: 0.5, ..p(false, MONITOR_GAIN_DB.0 as f64, MONITOR_GAIN_DB.1 as f64, self.st.monitor_gain_db as f64, -6.0, false) },
            Target::CbVol => TInfo { step: 0.5, ..p(false, CABLE_GAIN_DB.0 as f64, CABLE_GAIN_DB.1 as f64, self.st.cable_gain_db as f64, 0.0, false) },
            Target::Wz => TInfo { step: 1.0, ..p(false, 0.0, 100.0, self.wz.strength, 70.0, false) },
        }
    }

    pub fn tset(&mut self, t: Target, v: f64) {
        match t {
            Target::Param(id, key) => self.set_param(id, key, json!(v)),
            Target::Band(id, i, key) => {
                let arr = self.m.bands_with(id, i, key, json!(v));
                self.set_param(id, "bands", arr);
            }
            Target::Macro(i) => {
                self.macro_v[i] = Some(v);
                self.edit(Some(MACROS[i].module), move |c| macro_apply(c, i, v));
            }
            Target::InGain => self.set_ctl(Control::InputGainDb(v as f32)),
            Target::HpVol => self.set_ctl(Control::MonitorGainDb(v as f32)),
            Target::CbVol => self.set_ctl(Control::CableGainDb(v as f32)),
            Target::Wz => self.wz.strength = v.clamp(0.0, 100.0),
        }
    }

    pub fn knob_down(&mut self, t: Target, e: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let info = self.tinfo(t);
        if e.click_count >= 2 {
            self.drag = None;
            self.tset(t, info.def);
        } else {
            self.drag = Some(Drag::Knob { t, y0: pt_of(e.position).1, n0: info.norm() });
        }
        cx.notify();
    }

    pub fn knob_wheel(&mut self, t: Target, e: &ScrollEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let dy = px_of(e.delta.pixel_delta(px(20.0)).y);
        if dy == 0.0 {
            return;
        }
        let info = self.tinfo(t);
        let step = if e.modifiers.shift { 0.004 } else { 0.02 };
        let v = info.from_norm(info.norm() + dy.signum() * step);
        self.tset(t, v);
        cx.notify();
    }

    pub fn slider_down(&mut self, t: Target, key: SharedString, e: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let info = self.tinfo(t);
        if e.click_count >= 2 {
            self.tset(t, info.def);
            cx.notify();
            return;
        }
        let Some(b) = self.geo.borrow().get(&key).copied() else { return };
        let (x, _) = origin_of(b);
        let w = px_of(b.size.width).max(1.0);
        self.drag = Some(Drag::Slider { t, x, w });
        let v = info.from_norm((pt_of(e.position).0 - x) / w);
        self.tset(t, v);
        cx.notify();
    }

    fn drag_move(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = pt_of(e.position);
        match &self.drag {
            Some(Drag::Knob { t, y0, n0 }) => {
                let (t, y0, n0) = (*t, *y0, *n0);
                let info = self.tinfo(t);
                let v = info.from_norm(n0 + (y0 - y) / if e.modifiers.shift { 900.0 } else { 180.0 });
                if (v - info.v).abs() > 1e-9 {
                    self.tset(t, v);
                }
            }
            Some(Drag::Slider { t, x: x0, w }) => {
                let (t, x0, w) = (*t, *x0, *w);
                let info = self.tinfo(t);
                let v = info.from_norm((x - x0) / w);
                if (v - info.v).abs() > 1e-9 {
                    self.tset(t, v);
                }
            }
            Some(Drag::Viz(_)) => viz::drag_move(self, x, y, e.modifiers, window),
            None => {}
        }
        cx.notify();
    }

    fn drag_end(&mut self, cx: &mut Context<Self>) {
        if let Some(Drag::Viz(_)) = &self.drag {
            viz::drag_end(self);
        }
        self.drag = None;
        cx.notify();
    }

    // ---------- names ----------

    pub fn start_name(&mut self, key: &'static str, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.name_edit = Some(NameEdit { key, text, fresh: true, focus });
    }

    pub fn name_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ne) = self.name_edit.as_mut() else { return };
        let k = &e.keystroke;
        match k.key.as_str() {
            "enter" => return self.name_finish(true, window, cx),
            "escape" => return self.name_finish(false, window, cx),
            "backspace" => {
                if ne.fresh {
                    ne.text.clear();
                } else {
                    ne.text.pop();
                }
                ne.fresh = false;
            }
            _ => {
                if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
                    return;
                }
                if let Some(ch) = &k.key_char
                    && !ch.chars().any(char::is_control)
                {
                    if ne.fresh {
                        ne.text.clear();
                        ne.fresh = false;
                    }
                    if ne.text.chars().count() + ch.chars().count() <= 64 {
                        ne.text.push_str(ch);
                    }
                }
            }
        }
        cx.notify();
    }

    pub fn name_finish(&mut self, ok: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ne) = self.name_edit.take() else { return };
        window.focus(&self.focus, cx);
        let name = ne.text.trim().to_string();
        if ok && !name.is_empty() {
            if ne.key == "chain" {
                self.menu_open = false;
                self.save_chain_preset(&name);
            } else if let Some(spec) = MODS.iter().find(|m| m.id == ne.key) {
                self.save_module_preset(spec.id, &name);
            }
        }
        cx.notify();
    }

    pub fn free_name(list: &[PresetInfo], base: &str) -> String {
        let mut i = 1;
        while list.iter().any(|p| p.name == format!("{base} {i}")) {
            i += 1;
        }
        format!("{base} {i}")
    }

    // ---------- keys ----------

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        if k.key == "escape" {
            self.menu_open = false;
            self.open_dd = None;
            match &self.modal {
                Some(Modal::Settings(_)) | Some(Modal::Picker(_)) => self.modal = None,
                Some(Modal::Wizard) if !self.wz.busy() => wizard::close(self),
                _ => {}
            }
            self.clear_solo();
            cx.notify();
            return;
        }
        if (k.modifiers.control || k.modifiers.platform) && !k.modifiers.alt && (k.key == "z" || k.key == "y") {
            if matches!(self.modal, Some(Modal::Wizard) | Some(Modal::FirstRun)) {
                return;
            }
            self.hist_go(k.key == "z" && !k.modifiers.shift);
            cx.notify();
        }
        let _ = window;
    }

    // ---------- header ----------

    fn header(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let dirty = self.s.dirty();
        let undo = self.can_undo();
        let redo = self.can_redo();
        let preset_btn = div()
            .id("presetBtn")
            .flex()
            .items_center()
            .gap(px(6.0))
            .h(px(28.0))
            .px(px(11.0))
            .border_1()
            .border_color(c(if self.menu_open { LN3 } else { LN2 }))
            .bg(c(BG1))
            .rounded(px(6.0))
            .text_size(px(12.5))
            .cursor_pointer()
            .hover(|s| s.border_color(c(LN3)))
            .child(div().text_color(c(T2)).child("Пресет"))
            .child(div().text_color(c(T0)).font_weight(FontWeight::MEDIUM).child(self.preset_label()))
            .when(dirty, |d| {
                d.child(div().text_size(px(10.5)).text_color(c(WARN)).bg(ca(WARN, 0.1)).border_1().border_color(ca(WARN, 0.25)).px(px(5.0)).rounded(px(4.0)).line_height(px(16.0)).child("изменён"))
            })
            .child(icon(Icon::Chevron, 14.0, T1))
            .on_click(cx.listener(|ui, _, _, cx| {
                ui.menu_open = !ui.menu_open;
                ui.name_edit = None;
                cx.notify();
            }));
        let mut preset = div().relative().flex().flex_col().child(preset_btn);
        if self.menu_open {
            preset = preset.child(deferred(anchored().snap_to_window_with_margin(px(8.0)).child(self.preset_menu(cx))).with_priority(3));
        }
        let ic_btn = |key: &'static str, ic: Icon, on: bool, title: &'static str, back: bool, cx: &mut Context<Self>| {
            let mut d = div()
                .id(key)
                .flex()
                .items_center()
                .h(px(28.0))
                .px(px(8.0))
                .border_1()
                .border_color(c(LN2))
                .bg(c(BG1))
                .rounded(px(6.0))
                .child(icon(ic, 15.0, T1));
            if on {
                d = d.cursor_pointer().hover(|s| s.border_color(c(LN3))).on_click(cx.listener(move |ui, _, _, cx| {
                    ui.hist_go(back);
                    cx.notify();
                }));
            } else {
                d = d.opacity(0.35);
            }
            with_tip(d, title)
        };
        let lat = self.latency();
        let (lat_txt, lat_col, parts) = match lat {
            Some((i, p, o)) => {
                let tot = i + p + o;
                let col = if tot < 10.0 { OK } else if tot < 20.0 { WARN } else { ERR };
                (format!("{} мс", format!("{tot:.1}").replace('.', ",")), col, Some((i / tot.max(1e-9), p / tot.max(1e-9), o / tot.max(1e-9))))
            }
            None => ("—".into(), OK, None),
        };
        let mut mini = div().flex().gap(px(2.0)).w(px(44.0)).h(px(4.0)).rounded(px(2.0)).bg(c(BG3)).overflow_hidden();
        if let Some((a, b, cc)) = parts {
            mini = mini
                .child(div().h_full().w(px(44.0 * a as f32)).bg(c(0x71717a)))
                .child(div().h_full().w(px(44.0 * b as f32)).bg(c(OK)))
                .child(div().h_full().w(px(44.0 * cc as f32)).bg(c(0xd4d4d8)));
        }
        let lat_chip = with_tip(
            btn("latChip", Kind::Normal, cx, |ui, _, cx| {
                ui.modal = Some(Modal::Settings(SetTab::Lat));
                cx.notify();
            })
            .child(div().text_color(c(T2)).child("Задержка"))
            .child(div().font_family(MONO_FONT).font_weight(FontWeight::MEDIUM).text_color(c(lat_col)).child(lat_txt))
            .child(mini),
            "От микрофона до наушников. Нажми — драйвер и буфер",
        );
        let set_btn = with_tip(
            btn("setBtn", Kind::Normal, cx, |ui, _, cx| {
                ui.modal = Some(Modal::Settings(SetTab::Dev));
                cx.notify();
            })
            .child(icon(Icon::Gear, 14.0, T1))
            .child("Настройки"),
            "Устройства, драйвер, буфер",
        );
        let ab = seg(
            "abSeg",
            vec![
                seg_item("A", !self.s.on_b(), act(|ui, _, cx| {
                    ui.switch_ab(false);
                    cx.notify()
                })),
                seg_item("B", self.s.on_b(), act(|ui, _, cx| {
                    ui.switch_ab(true);
                    cx.notify()
                })),
            ],
            false,
            false,
            cx,
        );
        let on = !self.bypass || self.holding;
        let power = with_tip(
            div()
                .id("power")
                .flex()
                .items_center()
                .gap(px(8.0))
                .h(px(28.0))
                .pl(px(10.0))
                .pr(px(12.0))
                .rounded(px(999.0))
                .border_1()
                .text_size(px(12.5))
                .cursor_pointer()
                .border_color(if on { ca(OK, 0.35) } else { c(LN2) })
                .bg(if on { ca(OK, 0.08) } else { ca(0, 0.0) })
                .text_color(c(if on { 0xd1fae5 } else { T1 }))
                .child(div().size(px(8.0)).rounded_full().bg(c(if on { OK } else { 0x555555 })).when(on, |d| d.border(px(0.0))))
                .child(if on { "Обработка включена" } else { "Обработка выключена" })
                .on_click(cx.listener(|ui, _, _, cx| {
                    let next = !ui.bypass;
                    ui.holding = false;
                    ui.set_ctl(Control::Bypass(next));
                    cx.notify();
                })),
            "Включить или выключить всю обработку",
        );
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.0))
            .h(px(46.0))
            .pl(px(14.0))
            .pr(px(14.0))
            .border_b_1()
            .border_color(c(LN))
            .child(div().flex().items_center().gap(px(8.0)).font_weight(FontWeight::SEMIBOLD).text_size(px(13.5)).child(icon(Icon::Logo, 18.0, T0)).child("VoiceChain"))
            .child(div().w(px(1.0)).h(px(18.0)).bg(c(LN2)).mx(px(4.0)))
            .child(preset)
            .child(div().flex().gap(px(2.0)).child(ic_btn("undoBtn", Icon::Undo, undo, "Отменить (Ctrl+Z)", true, cx)).child(ic_btn("redoBtn", Icon::Redo, redo, "Повторить (Ctrl+Y)", false, cx)))
            .child(seg(
                "viewSeg",
                vec![
                    seg_item("Просто", !self.detail, act(|ui, _, cx| {
                        ui.clear_solo();
                        ui.detail = false;
                        cx.notify()
                    })),
                    seg_item("Подробно", self.detail, act(|ui, _, cx| {
                        ui.clear_solo();
                        ui.detail = true;
                        cx.notify()
                    })),
                ],
                false,
                false,
                cx,
            ))
            .child(div().flex_1())
            .child(lat_chip)
            .child(set_btn)
            .child(with_tip(div().id("abWrap").child(ab), "Две настройки для сравнения"))
            .child(power)
    }

    fn preset_menu(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let cur = self.s.preset().map(String::from);
        let item = |key: SharedString, name: String, desc: String, is_cur: bool, own: bool, a: Act, cx: &mut Context<Self>| {
            div()
                .id(key)
                .flex()
                .flex_col()
                .w_full()
                .px(px(8.0))
                .py(px(7.0))
                .rounded(px(6.0))
                .cursor_pointer()
                .when(is_cur, |d| d.bg(c(BG3)))
                .hover(|s| s.bg(c(BG3)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .child(name)
                        .when(own, |d| d.child(div().ml(px(6.0)).text_size(px(10.5)).text_color(c(T2)).font_weight(FontWeight::NORMAL).child("мой")))
                        .when(is_cur, |d| d.child(div().ml(px(6.0)).text_color(c(T2)).font_weight(FontWeight::NORMAL).child("✓"))),
                )
                .when(!desc.is_empty(), |d| d.child(div().text_size(px(12.0)).text_color(c(T2)).child(desc)))
                .on_click(cx.listener(move |ui, _, w, cx| {
                    a(ui, w, cx);
                    cx.notify();
                }))
        };
        let mut scroll = div().id("pmScroll").flex().flex_col().flex_1().min_h_0().overflow_y_scroll();
        let mut groups: Vec<(String, Vec<PresetInfo>)> = Vec::new();
        for p in self.chain_presets.iter().filter(|p| p.builtin) {
            let g = p.group.unwrap_or("Другие").to_string();
            match groups.iter_mut().find(|(n, _)| *n == g) {
                Some((_, l)) => l.push(p.clone()),
                None => groups.push((g, vec![p.clone()])),
            }
        }
        let own: Vec<PresetInfo> = self.chain_presets.iter().filter(|p| !p.builtin).cloned().collect();
        if !own.is_empty() {
            groups.push(("Мои".into(), own));
        }
        for (gi, (g, list)) in groups.into_iter().enumerate() {
            scroll = scroll.child(div().text_size(px(11.0)).text_color(c(T2)).px(px(8.0)).pt(px(if gi == 0 { 6.0 } else { 10.0 })).pb(px(4.0)).child(g.to_uppercase()));
            for p in list {
                let n = p.name.clone();
                let is_cur = cur.as_deref() == Some(p.name.as_str());
                scroll = scroll.child(item(
                    SharedString::from(format!("pm:{}", p.name)),
                    p.name.clone(),
                    p.description.clone(),
                    is_cur,
                    !p.builtin,
                    act(move |ui, _, _| {
                        ui.menu_open = false;
                        ui.load_chain_preset(&n);
                    }),
                    cx,
                ));
            }
        }
        let mut foot = div().flex().flex_col().flex_none().border_t_1().border_color(c(LN)).mt(px(6.0)).pt(px(6.0));
        if let Some(ne) = self.name_edit.as_ref().filter(|n| n.key == "chain") {
            foot = foot.child(div().flex().gap(px(6.0)).p(px(6.0)).child(name_field(ne, LN3, false, cx)));
        } else {
            foot = foot.child(item(
                "pm:save".into(),
                "Сохранить текущие настройки…".into(),
                "Появятся в этом списке".into(),
                false,
                false,
                act(|ui, w, cx| {
                    let builtin_named = ui.chain_presets.iter().any(|p| p.builtin && Some(p.name.as_str()) == ui.s.preset());
                    let def = if ui.s.dirty() || ui.s.preset().is_none() || builtin_named { Ui::free_name(&ui.chain_presets, "Мой голос") } else { ui.preset_label() };
                    ui.start_name("chain", def, w, cx);
                }),
                cx,
            ));
        }
        foot = foot.child(item(
            "pm:files".into(),
            "Импорт и экспорт…".into(),
            "Пресеты в файл и из файла".into(),
            false,
            false,
            act(|ui, _, _| {
                ui.menu_open = false;
                ui.modal = Some(Modal::Settings(SetTab::Pre));
            }),
            cx,
        ));
        div()
            .id("presetMenu")
            .occlude()
            .mt(px(6.0))
            .w(px(340.0))
            .max_h(px(560.0))
            .flex()
            .flex_col()
            .bg(c(BG1))
            .border_1()
            .border_color(c(LN2))
            .rounded(px(10.0))
            .p(px(6.0))
            .shadow_lg()
            .child(scroll)
            .child(foot)
            .on_mouse_down_out(cx.listener(|ui, _, _, cx| {
                if ui.name_edit.as_ref().is_some_and(|n| n.key == "chain") {
                    return;
                }
                ui.menu_open = false;
                cx.notify();
            }))
    }

    // ---------- banners ----------

    /// Shown after two or more dropouts within ten seconds: (slow, buffer, next buffer, extra ms, shared).
    pub fn dropout_advice(&self) -> Option<(bool, u32, u32, f64, bool)> {
        if !self.running || self.xr_hide_until.is_some_and(|t| Instant::now() < t) {
            return None;
        }
        let l = self.live.borrow();
        if l.dropouts_within(10.0) < 2 {
            return None;
        }
        let buf = if l.m.period_frames > 0 { l.m.period_frames } else { self.st.buffer_frames };
        let rate = if l.m.sample_rate > 0 { l.m.sample_rate as f64 } else { 48000.0 };
        let fixed = self.asio_live().is_some_and(|a| a.min_buffer == a.max_buffer);
        let next = if self.st.mode == Mode::Shared || fixed { 0 } else { [32u32, 64, 128, 256].into_iter().find(|s| *s > buf).unwrap_or(0) };
        let extra = if next > 0 { 2.0 * (next - buf) as f64 / rate * 1000.0 } else { 0.0 };
        Some((l.xr_peak >= 0.8, buf, next, extra, self.st.mode == Mode::Shared))
    }

    fn banners(&mut self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let mut box_ = div().flex().flex_col().gap(px(10.0)).mb(px(14.0));
        let mut any_ = false;
        if self.muted {
            any_ = true;
            box_ = box_.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .py(px(9.0))
                    .pl(px(14.0))
                    .pr(px(12.0))
                    .bg(c(0x7f1d1d))
                    .text_color(c(0xfee2e2))
                    .font_weight(FontWeight::MEDIUM)
                    .border_1()
                    .border_color(c(0x991b1b))
                    .rounded(px(10.0))
                    .child(icon(Icon::Mute, 16.0, 0xfee2e2))
                    .child("Заглушено для Discord")
                    .child(div().font_weight(FontWeight::NORMAL).text_color(c(0xfecaca)).text_size(px(12.5)).child("— в кабель идёт тишина, в наушниках слышно как обычно"))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("unmute")
                            .flex()
                            .items_center()
                            .h(px(26.0))
                            .px(px(9.0))
                            .rounded(px(6.0))
                            .bg(c(0xffffff))
                            .text_color(c(0x7f1d1d))
                            .text_size(px(12.0))
                            .cursor_pointer()
                            .child("Включить звук")
                            .on_click(cx.listener(|ui, _, _, cx| {
                                ui.set_ctl(Control::CableMuted(false));
                                cx.notify();
                            })),
                    ),
            );
        }
        let bn = |kind_err: bool, title: String, text: String, actions: Vec<Stateful<gpui::Div>>, close: Stateful<gpui::Div>| {
            let col = if kind_err { ERR } else { WARN };
            let icol = if kind_err { 0xf87171 } else { 0xfbbf24 };
            let mut acts = div().flex().flex_wrap().gap(px(8.0)).mt(px(10.0));
            let has = !actions.is_empty();
            for a in actions {
                acts = acts.child(a);
            }
            div()
                .flex()
                .items_start()
                .gap(px(12.0))
                .px(px(14.0))
                .py(px(12.0))
                .rounded(px(10.0))
                .border_1()
                .border_color(ca(col, 0.35))
                .bg(c(BG1))
                .child(div().flex().flex_none().items_center().justify_center().size(px(28.0)).rounded(px(7.0)).bg(ca(col, 0.15)).child(icon(Icon::Err, 16.0, icol)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(div().text_size(px(12.5)).text_color(c(T1)).mt(px(2.0)).line_height(px(19.0)).child(text))
                        .when(has, |d| d.child(acts)),
                )
                .child(close)
        };
        if let Some((slow, buf, next, extra, shared)) = self.dropout_advice() {
            any_ = true;
            let peak = (self.live.borrow().xr_peak * 100.0).round();
            let why = if slow { format!("Обработка не успевает: самый медленный буфер занял {peak} % отведённого ему времени.") } else { format!("Звуковое устройство не успевает с буфером {buf} сэмплов.") };
            let fix = if next > 0 {
                format!("Буфер {next} добавит около {extra:.1} мс задержки, зато звук пойдёт без щелчков.")
            } else if shared {
                "В общем режиме размер буфера выбирает Windows — попробуй монопольный режим или ASIO.".into()
            } else if slow {
                "Выключи модули, которые сейчас не нужны, или закрой тяжёлые программы.".into()
            } else {
                "Буфер уже самый большой — закрой тяжёлые программы или обнови драйвер звуковой карты.".into()
            };
            let mut acts = Vec::new();
            if next > 0 {
                acts.push(btn("bufup", Kind::SmallPrimary, cx, move |ui, _, cx| {
                    let mut cfg = ui.audio_cfg();
                    cfg.buffer_frames = next;
                    ui.apply_audio(cfg);
                    cx.notify();
                }).child(format!("Увеличить буфер до {next}")));
            }
            let close = close_x("hidedrop", "Скрыть на минуту", cx, |ui, _, cx| {
                ui.xr_hide_until = Some(Instant::now() + Duration::from_secs(60));
                cx.notify();
            });
            box_ = box_.child(bn(false, "Звук прерывается — слышны щелчки".into(), format!("{why} {fix}"), acts, close));
        }
        if !self.running && !self.restarting
            && let Some(msg) = self.engine_msg.clone()
        {
            any_ = true;
            let acts = vec![
                btn("retry", Kind::SmallPrimary, cx, |ui, _, cx| {
                    let cfg = ui.audio_cfg();
                    ui.apply_audio(cfg);
                    cx.notify();
                })
                .child("Повторить"),
                btn("device", Kind::Small, cx, |ui, _, cx| {
                    ui.modal = Some(Modal::Settings(SetTab::Dev));
                    cx.notify();
                })
                .child("Выбрать другое устройство"),
            ];
            let close = close_x("hideerr", "Скрыть", cx, |ui, _, cx| {
                ui.engine_msg = None;
                cx.notify();
            });
            box_ = box_.child(bn(true, "Звук остановлен".into(), msg, acts, close));
        }
        any_.then_some(box_)
    }

    // ---------- status bar ----------

    fn status_bar(&self) -> impl IntoElement {
        let l = self.live.borrow();
        let fresh = l.fresh;
        let (cls, text) = if self.restarting {
            (WARN, "Перезапуск звука…")
        } else if self.running {
            (OK, "Работает")
        } else if self.engine_msg.is_some() {
            (ERR, "Остановлено")
        } else {
            (0x555555, "Звук не запущен")
        };
        let txt_col = if self.running { T1 } else if self.engine_msg.is_some() { 0xfca5a5 } else { T2 };
        let mut sb = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(18.0))
            .h(px(28.0))
            .px(px(14.0))
            .border_t_1()
            .border_color(c(LN))
            .text_size(px(11.5))
            .font_family(MONO_FONT)
            .text_color(c(T2))
            .child(div().flex().items_center().gap(px(6.0)).text_color(c(txt_col)).child(div().size(px(6.0)).rounded_full().bg(c(cls))).child(text));
        if fresh {
            let m = &l.m;
            if m.sample_rate > 0 {
                sb = sb.child(format!("{} кГц", trim_num(m.sample_rate as f64 / 1000.0, 1)));
            }
            if m.period_frames > 0 {
                sb = sb.child(format!("буфер {}", m.period_frames));
            }
            let pct = |v: f64| format!("{} %", (live::fin(v, 0.0) * 100.0).round());
            let peak_col = if l.xr_peak >= 0.9 { 0xf87171 } else if l.xr_peak >= 0.6 { 0xfbbf24 } else { T2 };
            sb = sb.child(
                with_tip(
                    div().id("sbCpu").text_color(c(peak_col)).child(format!("нагрузка {} · пик {}", pct(m.callback_load as f64), pct(l.xr_peak))),
                    "Какая доля времени каждого буфера уходит на обработку. Пик около 100 % — звук начнёт прерываться.",
                ),
            );
            let n = l.xr_times.len();
            sb = sb.child(with_tip(
                div().id("sbX").when(n > 0, |d| d.text_color(c(0xf87171))).child(if n > 0 { format!("сбоев за минуту: {n}") } else { "без сбоев".into() }),
                format!("Сбой — пропуск звука, слышен как щелчок. Всего с запуска: {}", m.xruns),
            ));
        }
        sb.child(div().flex_1()).child("VoiceChain 0.1")
    }

    fn toast_el(&self) -> Option<impl IntoElement> {
        let (t, _) = self.toast.as_ref()?;
        Some(
            div().absolute().bottom(px(44.0)).left_0().right_0().flex().justify_center().child(
                div()
                    .max_w(px(720.0))
                    .bg(c(T0))
                    .text_color(c(0))
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .px(px(14.0))
                    .py(px(8.0))
                    .rounded(px(8.0))
                    .shadow_lg()
                    .child(t.clone()),
            ),
        )
    }

    /// A dialog frame over a dark backdrop; a click on the backdrop runs `on_backdrop`.
    pub fn dialog(&self, key: &'static str, w: f32, h: Option<f32>, body: impl IntoElement, cx: &mut Context<Self>, on_backdrop: impl Fn(&mut Ui, &mut Window, &mut Context<Ui>) + 'static) -> impl IntoElement {
        div()
            .id(key)
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p(px(20.0))
            .bg(ca(0, 0.72))
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(move |ui, _, w, cx| {
                on_backdrop(ui, w, cx);
                cx.notify();
            }))
            .child(
                div()
                    .id(SharedString::from(format!("{key}:box")))
                    .flex()
                    .flex_col()
                    .w(px(w))
                    .max_w_full()
                    .max_h_full()
                    .when_some(h, |d, h| d.h(px(h)))
                    .bg(c(BG1))
                    .border_1()
                    .border_color(c(LN2))
                    .rounded(px(14.0))
                    .shadow_lg()
                    .min_h_0()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(body),
            )
    }

    pub fn dialog_head(title: &str, sub: Option<String>, ic: Option<Icon>) -> gpui::Div {
        let mut h = div().flex().flex_none().items_center().gap(px(10.0)).py(px(13.0)).pl(px(16.0)).pr(px(14.0)).border_b_1().border_color(c(LN));
        if let Some(i) = ic {
            h = h.child(icon(i, 16.0, T1));
        }
        h = h.child(div().text_size(px(14.5)).font_weight(FontWeight::SEMIBOLD).child(title.to_string()));
        if let Some(s) = sub {
            h = h.child(div().text_size(px(11.5)).font_family(MONO_FONT).text_color(c(T2)).child(s));
        }
        h
    }

    pub fn steps_bar(n: usize, cur: usize) -> gpui::Div {
        let mut d = div().flex().gap(px(4.0)).ml_auto();
        for i in 0..n {
            d = d.child(div().w(px(22.0)).h(px(3.0)).rounded(px(2.0)).bg(c(if i == cur { T0 } else if i < cur { T2 } else { LN2 })));
        }
        d
    }

    fn picker(&mut self, group: Option<&'static str>, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = chain_rows(&self.m);
        let mut f = vec![seg_item("Все", group.is_none(), act(|ui, _, cx| {
            ui.modal = Some(Modal::Picker(None));
            cx.notify()
        }))];
        for r in &rows {
            let l = r.label;
            f.push(seg_item(l, group == Some(l), act(move |ui, _, cx| {
                ui.modal = Some(Modal::Picker(Some(l)));
                cx.notify()
            })));
        }
        let mut list: Vec<&'static str> = rows.iter().filter(|r| group.is_none_or(|g| g == r.label)).flat_map(|r| r.ids.clone()).collect();
        list.sort_by_key(|id| self.in_rack(id));
        let mut l = div().id("pkL").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().px(px(10.0)).pt(px(4.0)).pb(px(12.0));
        for id in list {
            let s = spec(id);
            let right = if self.in_rack(id) {
                div().px(px(6.0)).text_size(px(12.0)).text_color(c(OK)).whitespace_nowrap().child("уже в цепочке").into_any_element()
            } else {
                btn(SharedString::from(format!("pk:{id}")), Kind::SmallPrimary, cx, move |ui, _, cx| {
                    ui.add_module(id);
                    cx.notify();
                })
                .child("Добавить")
                .into_any_element()
            };
            l = l.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .px(px(6.0))
                    .py(px(10.0))
                    .border_b_1()
                    .border_color(c(LN))
                    .child(div().flex_none().size(px(8.0)).rounded_full().bg(c(s.color)))
                    .child(div().flex().flex_col().flex_1().min_w_0().child(div().font_weight(FontWeight::MEDIUM).child(s.name)).child(div().text_size(px(12.0)).text_color(c(T2)).line_height(px(17.0)).child(s.desc)))
                    .child(right),
            );
        }
        let body = div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(Self::dialog_head("Добавить в цепочку", None, None).child(div().ml_auto().child(close_x("pkX", "Закрыть", cx, |ui, _, cx| {
                ui.modal = None;
                cx.notify();
            }))))
            .child(div().flex().mx(px(16.0)).mt(px(12.0)).child(seg("pkF", f, false, false, cx)))
            .child(div().px(px(16.0)).pt(px(8.0)).pb(px(10.0)).border_b_1().border_color(c(LN)).child(note("Порядок обработки задан заранее: модуль сам встанет туда, где работает лучше всего. Перетаскивать ничего не нужно.", true)))
            .child(l);
        self.dialog("pk", 600.0, Some(640.0), body, cx, |ui, _, _| ui.modal = None)
    }
}

impl Render for Ui {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = f32::from(window.viewport_size().width) < 1280.0;
        let mut main = div().id("main").flex().flex_col().flex_1().min_w_0().min_h_0().p(px(16.0));
        if let Some(b) = self.banners(cx) {
            main = main.child(b);
        }
        main = if self.detail { main.child(editor::render(self, cx)) } else { main.overflow_y_scroll().child(simple::render(self, narrow, cx)) };
        let body = div().flex().flex_1().min_h_0().child(side::render(self, cx)).child(main);
        let mut root = div()
            .id("root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|ui, e: &KeyDownEvent, w, cx| ui.key_down(e, w, cx)))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(c(BG))
            .text_color(c(T0))
            .text_size(px(13.0))
            .font_family(UI_FONT)
            .child(self.header(cx))
            .child(body)
            .child(self.status_bar());
        match self.modal.clone() {
            Some(Modal::Picker(g)) => root = root.child(self.picker(g, cx)),
            Some(Modal::Settings(tab)) => root = root.child(settings::render(self, tab, cx)),
            Some(Modal::Wizard) => root = root.child(wizard::render(self, cx)),
            Some(Modal::FirstRun) => root = root.child(first_run::render(self, cx)),
            None => {}
        }
        if let Some(t) = self.toast_el() {
            root = root.child(t);
        }
        if self.drag.is_some() {
            let cursor_ns = matches!(self.drag, Some(Drag::Knob { .. }));
            root = root.child(
                div()
                    .id("dragOverlay")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .when(cursor_ns, |d| d.cursor_ns_resize())
                    .on_mouse_move(cx.listener(|ui, e: &MouseMoveEvent, w, cx| ui.drag_move(e, w, cx)))
                    .on_mouse_up(MouseButton::Left, cx.listener(|ui, _: &MouseUpEvent, _, cx| ui.drag_end(cx))),
            );
        }
        root
    }
}

/// The geometry recorder: a transparent layer that remembers where it was laid out.
pub fn geo_probe(geo: &Geo, key: impl Into<SharedString>) -> impl IntoElement {
    let geo = geo.clone();
    let key: SharedString = key.into();
    gpui::canvas(move |b, _, _| {
        geo.borrow_mut().insert(key, b);
    }, |_, _, _, _| {})
    .absolute()
    .inset_0()
}

/// Runs the app: tray, hotkeys, the window, and the loop that ties them to the engine.
pub fn run(core: Arc<Core>) {
    use crate::system::{autostart, hotkeys::Hotkeyer, single, tray::Tray, Request};
    gpui_platform::application().run(move |cx: &mut App| {
        let s = core.settings.get();
        let names = |list: &[PresetInfo]| list.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        let chain_names = names(&crate::core::presets::list("chain").unwrap_or_default());
        let mut tray = Tray::new(core.bypass(), core.cable_muted(), &chain_names);
        let mut hk = Hotkeyer::new();
        if let Err(e) = hk.apply(&s.hotkeys) {
            core.settings.report(format!("Горячие клавиши не включились: {e}"));
        }
        if s.autostart
            && let Err(e) = autostart::set(true)
        {
            core.settings.report(format!("Не удалось обновить автозапуск: {e}"));
        }
        let ui = cx.new(|cx| Ui::new(core.clone(), cx));
        let open = Rc::new(std::cell::Cell::new(false));
        {
            let core = core.clone();
            cx.on_app_quit(move |_| {
                core.shutdown();
                async {}
            })
            .detach();
        }
        {
            let ui = ui.clone();
            let open = open.clone();
            cx.on_window_closed(move |cx, _| {
                if cx.windows().is_empty() {
                    open.set(false);
                    ui.update(cx, |ui, _| ui.on_close());
                }
            })
            .detach();
        }
        let show = {
            let ui = ui.clone();
            let open = open.clone();
            Rc::new(move |cx: &mut App| {
                if open.get() {
                    if let Some(w) = cx.windows().first() {
                        let _ = w.update(cx, |_, win, _| win.activate_window());
                    }
                    return;
                }
                open.set(true);
                let ui = ui.clone();
                let bounds = Bounds::centered(None, gpui::size(px(1440.0), px(900.0)), cx);
                let opts = gpui::WindowOptions {
                    window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                    titlebar: Some(gpui::TitlebarOptions { title: Some("VoiceChain".into()), ..Default::default() }),
                    window_min_size: Some(gpui::size(px(1100.0), px(700.0))),
                    ..Default::default()
                };
                cx.open_window(opts, move |w, cx| {
                    ui.update(cx, |ui, cx| ui.on_open(w, cx));
                    ui
                })
                .detach_and_log_err(cx);
            })
        };
        if !(autostart::started_at_login() && s.start_minimized) {
            show(cx);
        }
        let show2 = show.clone();
        let core2 = core.clone();
        cx.spawn(async move |cx| {
            let mut reqs = Vec::new();
            let mut tick: u64 = 0;
            loop {
                let fast = open.get();
                cx.background_executor().timer(Duration::from_millis(if fast { 33 } else { 100 })).await;
                tick += 1;
                let quit = cx
                    .update(|cx| {
                        reqs.clear();
                        tray.poll(&mut reqs);
                        hk.poll(&mut reqs);
                        if single::take_show_request() {
                            reqs.push(Request::ShowWindow);
                        }
                        let mut quit = false;
                        for r in reqs.drain(..) {
                            match r {
                                Request::ShowWindow => show2(cx),
                                Request::ToggleBypass => core2.set_control(Control::Bypass(!core2.bypass())),
                                Request::ToggleMute => core2.set_control(Control::CableMuted(!core2.cable_muted())),
                                Request::LoadPreset(name) => match core2.load_preset("chain", &name) {
                                    Ok(_) => core2.events.push(Event::State),
                                    Err(e) => core2.events.push(Event::Warning(e)),
                                },
                                Request::Quit => quit = true,
                            }
                        }
                        let events = core2.events.take();
                        for e in &events {
                            match e {
                                Event::Controls => tray.sync(core2.bypass(), core2.cable_muted()),
                                Event::Presets => {
                                    let n = names(&crate::core::presets::list("chain").unwrap_or_default());
                                    tray.set_presets(core2.bypass(), core2.cable_muted(), &n);
                                }
                                _ => {}
                            }
                        }
                        if tick % 30 == 0 {
                            tray.sync(core2.bypass(), core2.cable_muted());
                        }
                        ui.update(cx, |ui, cx| {
                            ui.on_events(&events, cx);
                            if open.get() {
                                ui.tick(cx);
                            }
                        });
                        if quit {
                            cx.quit();
                        }
                        quit
                    });
                if quit {
                    break;
                }
            }
        })
        .detach();
    });
}
