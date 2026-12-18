//! The editing session: the chain being edited and everything that hangs on it — the preset it
//! came from, unsaved edits, the rack, undo/redo, the A/B variants, the active module preset
//! chips and band solo. Every change goes through one [`Store`] (in the app: settings plus the
//! audio thread; in tests: a fake), so these rules live in one place and are tested without a
//! window or a sound card.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use crate::chain::{is_module, module_ids, ChainState, Solo};
use crate::modules::EQ_BANDS;

/// Undo steps kept.
const HISTORY: usize = 60;
/// Edits closer together than this make one undo step (a knob drag is one step).
const SETTLE: Duration = Duration::from_millis(400);

/// Where the chain is kept and played. Calls that return a chain return it as stored.
pub trait Store {
    /// Edits the stored chain in place and marks it the user's own (no preset name). `f` is
    /// called once; an error leaves the chain as it was.
    fn edit(&self, f: &mut dyn FnMut(&mut ChainState) -> Result<(), String>) -> Result<ChainState, String>;
    /// Replaces the whole chain (validated) and names the preset it is.
    fn replace(&self, chain: ChainState, preset: Option<String>) -> Result<ChainState, String>;
    /// Loads a preset: `scope` is `"chain"` or a module id.
    fn load_preset(&self, scope: &str, name: &str) -> Result<ChainState, String>;
    /// What is heard soloed. Never saved.
    fn hear_solo(&self, solo: Solo);
    /// Remembers the rack: modules taken out of it, and what «Выкл. все» switched off.
    fn save_rack(&self, removed: Vec<String>, all_off: Vec<String>);
}

/// What «Выкл. все» / «Вернуть» did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AllToggle {
    /// Switched off this many modules.
    Off(usize),
    /// Switched these modules back on.
    On(Vec<&'static str>),
    /// Nothing was on and nothing to bring back.
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
struct Snap {
    chain: ChainState,
    preset: Option<String>,
    dirty: bool,
    removed: BTreeSet<String>,
    all_off: Vec<String>,
}

impl Snap {
    /// Only the sound and the rack make an undo step; a new preset name alone does not.
    fn same_sound(&self, o: &Snap) -> bool {
        self.removed == o.removed && self.chain == o.chain
    }
}

pub struct Session {
    chain: ChainState,
    preset: Option<String>,
    dirty: bool,
    removed: BTreeSet<String>,
    all_off: Vec<String>,
    chips: BTreeMap<String, String>,
    solo: Option<(&'static str, usize)>,
    /// While a band is soloed only as long as it is held: the solo to go back to.
    held: Option<Option<usize>>,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    cur: Snap,
    pending: Option<Instant>,
    on_b: bool,
    slots: [Option<Snap>; 2],
    rev: u64,
    loads: u64,
}

fn is_on(c: &ChainState, id: &str) -> bool {
    c.enabled(id).unwrap_or(false)
}

/// The modules with a band solo and how many bands they have now.
fn solo_bands(c: &ChainState, id: &str) -> Option<usize> {
    match id {
        "eq" => Some(EQ_BANDS),
        "mb" => Some(c.mb.count as usize),
        _ => None,
    }
}

/// Band `b` of module `id` exists, is on, and the module is on: soloing it makes a sound.
fn band_heard(c: &ChainState, id: &str, b: usize) -> bool {
    let band_on = match id {
        "eq" => c.eq.bands.get(b).is_some_and(|x| x.on),
        "mb" => c.mb.bands.get(b).is_some_and(|x| x.on),
        _ => false,
    };
    is_on(c, id) && band_on && solo_bands(c, id).is_some_and(|n| b < n)
}

fn static_id(id: &str) -> Option<&'static str> {
    module_ids().find(|m| *m == id)
}

impl Session {
    /// `removed` is the stored rack; `None` (first start) puts only the modules that are on in it.
    pub fn new(store: &dyn Store, chain: ChainState, preset: Option<String>, removed: Option<Vec<String>>, all_off: Vec<String>) -> Self {
        let first = removed.is_none();
        let removed: BTreeSet<String> = match removed {
            Some(r) => r.into_iter().filter(|id| is_module(id)).collect(),
            None => module_ids().filter(|id| !is_on(&chain, id)).map(String::from).collect(),
        };
        let cur = Snap { chain: chain.clone(), preset: preset.clone(), dirty: false, removed: removed.clone(), all_off: all_off.clone() };
        let mut s = Self {
            chain: ChainState::default(),
            preset,
            dirty: false,
            removed,
            all_off,
            chips: BTreeMap::new(),
            solo: None,
            held: None,
            undo: Vec::new(),
            redo: Vec::new(),
            cur,
            pending: None,
            on_b: false,
            slots: [None, None],
            rev: 0,
            loads: 0,
        };
        s.took(store, chain);
        if first {
            s.save_rack(store);
        }
        s.cur = s.snap();
        s
    }

    // ---------- reading ----------

    pub fn chain(&self) -> &ChainState {
        &self.chain
    }

    /// The preset the chain came from, if any (it may have been edited since: see [`Self::dirty`]).
    pub fn preset(&self) -> Option<&str> {
        self.preset.as_deref()
    }

    /// Edited since the preset was loaded or saved.
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// The chain is exactly the preset `name`.
    pub fn is_preset(&self, name: &str) -> bool {
        self.preset.as_deref() == Some(name) && !self.dirty
    }

    /// A module is in the rack when it is on or was never taken out.
    pub fn in_rack(&self, id: &str) -> bool {
        is_on(&self.chain, id) || !self.removed.contains(id)
    }

    /// What «Вернуть» would switch back on.
    pub fn all_off(&self) -> Vec<&'static str> {
        self.all_off.iter().filter_map(|id| static_id(id)).collect()
    }

    /// The module preset whose values the module has now.
    pub fn chip(&self, id: &str) -> Option<&str> {
        self.chips.get(id).map(String::as_str)
    }

    pub fn solo(&self) -> Option<(&'static str, usize)> {
        self.solo
    }

    /// The soloed band of module `id`.
    pub fn solo_band(&self, id: &str) -> Option<usize> {
        self.solo.filter(|(s, _)| *s == id).map(|(_, b)| b)
    }

    pub fn on_b(&self) -> bool {
        self.on_b
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.pending.is_some()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Changes whenever the chain does.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// Changes whenever a whole chain is loaded (preset, undo, A/B, wizard): what the window
    /// keeps about knobs being turned is stale then.
    pub fn loads(&self) -> u64 {
        self.loads
    }

    // ---------- the rules every change goes through ----------

    fn snap(&self) -> Snap {
        Snap { chain: self.chain.clone(), preset: self.preset.clone(), dirty: self.dirty, removed: self.removed.clone(), all_off: self.all_off.clone() }
    }

    fn save_rack(&self, store: &dyn Store) {
        store.save_rack(self.removed.iter().cloned().collect(), self.all_off.clone());
    }

    /// The chain changed: a module that is on is in the rack (a preset that switched it on
    /// brings it back), and a solo whose module is off or whose band is gone stops.
    fn took(&mut self, store: &dyn Store, chain: ChainState) {
        self.chain = chain;
        self.rev += 1;
        let before = self.removed.len();
        let c = &self.chain;
        self.removed.retain(|id| !is_on(c, id));
        if self.removed.len() != before {
            self.save_rack(store);
        }
        let gone = self.solo.is_some_and(|(id, b)| !band_heard(&self.chain, id, b));
        if gone {
            self.clear_solo(store);
        }
    }

    /// A whole chain from outside the knobs: solo and module preset chips start over.
    fn loaded(&mut self, store: &dyn Store, chain: ChainState, preset: Option<String>, dirty: bool) {
        self.clear_solo(store);
        self.chips.clear();
        self.loads += 1;
        self.took(store, chain);
        self.preset = preset;
        self.dirty = dirty;
    }

    fn mark(&mut self, now: Instant) {
        self.pending = Some(now + SETTLE);
    }

    // ---------- editing ----------

    /// Edits the chain; `module` is the module edited (its preset chip no longer matches).
    pub fn edit(&mut self, store: &dyn Store, module: Option<&str>, now: Instant, f: impl FnOnce(&mut ChainState) -> Result<(), String>) -> Result<(), String> {
        let mut f = Some(f);
        let chain = store.edit(&mut |c| f.take().map_or(Ok(()), |f| f(c)))?;
        if let Some(id) = module {
            self.chips.remove(id);
        }
        self.dirty = true;
        self.took(store, chain);
        self.mark(now);
        Ok(())
    }

    /// The EQ and de-esser before or after the compressors. The chain is no longer a preset.
    pub fn set_post_tone(&mut self, store: &dyn Store, want: bool, now: Instant) -> Result<(), String> {
        if want == self.chain.post_tone {
            return Ok(());
        }
        self.edit(store, None, now, |c| {
            c.post_tone = want;
            Ok(())
        })?;
        self.preset = None;
        Ok(())
    }

    /// The chain was changed below the window (the reference recorder wrote `module`).
    pub fn edited_outside(&mut self, store: &dyn Store, chain: ChainState, module: &str, now: Instant) {
        self.chips.remove(module);
        self.dirty = true;
        self.took(store, chain);
        self.mark(now);
    }

    /// The chain was replaced below the window (tray preset, voice match): a fresh start.
    pub fn replaced_outside(&mut self, store: &dyn Store, chain: ChainState, preset: Option<String>, now: Instant) {
        let dirty = preset.is_none();
        self.loaded(store, chain, preset, dirty);
        self.mark(now);
    }

    /// Picks up the stored chain as it is now, without an undo step (the window reopened).
    pub fn resync(&mut self, store: &dyn Store, chain: ChainState, preset: Option<String>) {
        if chain != self.chain {
            self.took(store, chain);
        }
        self.preset = preset;
    }

    /// The preset got this name below the window (saved from the tray).
    pub fn named(&mut self, preset: String) {
        self.preset = Some(preset);
    }

    // ---------- presets ----------

    pub fn load_chain_preset(&mut self, store: &dyn Store, name: &str, now: Instant) -> Result<(), String> {
        let chain = store.load_preset("chain", name)?;
        self.loaded(store, chain, Some(name.to_string()), false);
        self.mark(now);
        Ok(())
    }

    pub fn load_module_preset(&mut self, store: &dyn Store, id: &str, name: &str, now: Instant) -> Result<(), String> {
        let chain = store.load_preset(id, name)?;
        self.unsolo(store, id);
        self.took(store, chain);
        self.chips.insert(id.to_string(), name.to_string());
        self.dirty = true;
        self.mark(now);
        Ok(())
    }

    /// The chain was saved as preset `name`.
    pub fn saved_chain_preset(&mut self, name: &str) {
        self.preset = Some(name.trim().to_string());
        self.dirty = false;
    }

    /// Module `id` was saved as its preset `name`.
    pub fn saved_module_preset(&mut self, id: &str, name: &str) {
        self.chips.insert(id.to_string(), name.trim().to_string());
    }

    /// A whole chain from the voice wizard.
    pub fn apply(&mut self, store: &dyn Store, chain: ChainState, preset: Option<String>, dirty: bool, now: Instant) -> Result<(), String> {
        let chain = store.replace(chain, preset.clone())?;
        self.loaded(store, chain, preset, dirty);
        self.mark(now);
        Ok(())
    }

    // ---------- solo ----------

    /// Solos a band of the EQ or the multiband (`None`: that module's solo off). One band at
    /// a time across the chain.
    pub fn set_solo(&mut self, store: &dyn Store, id: &str, band: Option<usize>) -> Result<(), String> {
        let n = solo_bands(&self.chain, id).ok_or_else(|| format!("У модуля «{id}» нет прослушивания полосы"))?;
        let Some(b) = band else {
            self.unsolo(store, id);
            return Ok(());
        };
        if b >= n {
            return Err(format!("{id}: номер полосы от 1 до {n}"));
        }
        if !band_heard(&self.chain, id, b) {
            return Err("Соло работает, когда модуль и полоса включены".into());
        }
        let id = static_id(id).ok_or_else(|| format!("Неизвестный модуль «{id}»"))?;
        self.solo = Some((id, b));
        store.hear_solo(match id {
            "eq" => Solo { eq: Some(b), mb: None },
            _ => Solo { eq: None, mb: Some(b) },
        });
        Ok(())
    }

    /// Solos a band only while it is held; [`Self::release_solo`] goes back to what was before.
    pub fn hold_solo(&mut self, store: &dyn Store, id: &str, band: usize) -> Result<(), String> {
        let before = self.solo_band(id);
        self.set_solo(store, id, Some(band))?;
        self.held = Some(before);
        Ok(())
    }

    pub fn release_solo(&mut self, store: &dyn Store, id: &str) -> Result<(), String> {
        match self.held.take() {
            Some(before) => self.set_solo(store, id, before),
            None => Ok(()),
        }
    }

    /// Stops module `id`'s solo.
    pub fn unsolo(&mut self, store: &dyn Store, id: &str) {
        if self.solo.is_some_and(|(s, _)| s == id) {
            self.clear_solo(store);
        }
    }

    pub fn clear_solo(&mut self, store: &dyn Store) {
        self.held = None;
        if self.solo.take().is_some() {
            store.hear_solo(Solo::default());
        }
    }

    // ---------- the rack ----------

    /// Takes a module out of the rack (and switches it off).
    pub fn remove_module(&mut self, store: &dyn Store, id: &str, now: Instant) -> Result<(), String> {
        if !is_module(id) {
            return Err(format!("Неизвестный модуль «{id}»"));
        }
        let id = id.to_string();
        if is_on(&self.chain, &id) {
            let key = id.clone();
            self.edit(store, Some(&id), now, move |c| c.set_enabled(&key, false))?;
        } else {
            self.mark(now);
        }
        self.removed.insert(id);
        self.save_rack(store);
        Ok(())
    }

    /// Puts a module back in the rack, switched on.
    pub fn add_module(&mut self, store: &dyn Store, id: &str, now: Instant) -> Result<(), String> {
        if !is_on(&self.chain, id) {
            let key = id.to_string();
            self.edit(store, Some(id), now, move |c| c.set_enabled(&key, true))?;
        }
        if self.removed.remove(id) {
            self.save_rack(store);
        }
        Ok(())
    }

    /// «Выкл. все» while something is on, «Вернуть» after it.
    pub fn all_toggle(&mut self, store: &dyn Store, now: Instant) -> Result<AllToggle, String> {
        let on: Vec<&'static str> = module_ids().filter(|id| is_on(&self.chain, id)).collect();
        if !on.is_empty() {
            let ids = on.clone();
            self.edit(store, None, now, move |c| ids.iter().try_for_each(|id| c.set_enabled(id, false)))?;
            self.all_off = on.iter().map(|s| s.to_string()).collect();
            self.save_rack(store);
            return Ok(AllToggle::Off(on.len()));
        }
        let back = self.all_off();
        if back.is_empty() {
            return Ok(AllToggle::Nothing);
        }
        let ids = back.clone();
        self.edit(store, None, now, move |c| ids.iter().try_for_each(|id| c.set_enabled(id, true)))?;
        self.all_off.clear();
        self.save_rack(store);
        Ok(AllToggle::On(back))
    }

    // ---------- undo / redo ----------

    /// Call often: closes an undo step once edits have settled.
    pub fn tick(&mut self, now: Instant) {
        if self.pending.is_some_and(|t| now >= t) {
            self.commit();
        }
    }

    fn commit(&mut self) {
        self.pending = None;
        let s = self.snap();
        let cur = std::mem::replace(&mut self.cur, s.clone());
        if !s.same_sound(&cur) {
            self.undo.push(cur);
            if self.undo.len() > HISTORY {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    /// One step back (`back`) or forward. `Ok(false)`: nothing to step to.
    pub fn step(&mut self, store: &dyn Store, back: bool) -> Result<bool, String> {
        if self.pending.is_some() {
            self.commit();
        }
        let Some(s) = (if back { self.undo.pop() } else { self.redo.pop() }) else { return Ok(false) };
        match store.replace(s.chain.clone(), s.preset.clone()) {
            Ok(chain) => {
                let was = self.cur.clone();
                if back {
                    self.redo.push(was);
                } else {
                    self.undo.push(was);
                }
                self.restore(store, chain, &s);
                self.cur = self.snap();
                Ok(true)
            }
            Err(e) => {
                if back {
                    self.undo.push(s);
                } else {
                    self.redo.push(s);
                }
                Err(e)
            }
        }
    }

    /// Back to a snapshot: the chain, its name, the rack and «Выкл. все».
    fn restore(&mut self, store: &dyn Store, chain: ChainState, s: &Snap) {
        self.removed = s.removed.clone();
        self.all_off = s.all_off.clone();
        self.loaded(store, chain, s.preset.clone(), s.dirty);
        self.save_rack(store);
    }

    // ---------- A/B ----------

    /// Switches to variant B (`to_b`) or A. A variant never visited starts as a copy of the
    /// current one. `Ok(None)`: already there; `Ok(Some(fresh))`: switched.
    pub fn switch_ab(&mut self, store: &dyn Store, to_b: bool, now: Instant) -> Result<Option<bool>, String> {
        if to_b == self.on_b {
            return Ok(None);
        }
        let here = self.snap();
        let to = to_b as usize;
        let fresh = self.slots[to].is_none();
        let target = self.slots[to].clone().unwrap_or_else(|| here.clone());
        let chain = store.replace(target.chain.clone(), target.preset.clone())?;
        self.slots[self.on_b as usize] = Some(here);
        self.slots[to] = Some(target.clone());
        self.on_b = to_b;
        self.restore(store, chain, &target);
        self.mark(now);
        Ok(Some(fresh))
    }

    /// The current chain becomes A and `chain` becomes B, and B plays (the wizard's «Сравнить»).
    pub fn compare_in_b(&mut self, store: &dyn Store, chain: ChainState, preset: Option<String>, now: Instant) -> Result<(), String> {
        let b = Snap { chain, preset, dirty: true, removed: self.removed.clone(), all_off: self.all_off.clone() };
        let (keep_on_b, keep_b) = (self.on_b, self.slots[1].take());
        self.on_b = false;
        self.slots[1] = Some(b);
        match self.switch_ab(store, true, now) {
            Ok(_) => Ok(()),
            Err(e) => {
                self.on_b = keep_on_b;
                self.slots[1] = keep_b;
                Err(e)
            }
        }
    }
}
