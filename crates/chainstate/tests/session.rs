use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use voicechain_chainstate::session::{AllToggle, Session, Store};
use voicechain_chainstate::{ChainState, Solo};

/// The app's store without settings or sound: remembers what it was told.
#[derive(Default)]
struct Fake {
    chain: RefCell<ChainState>,
    preset: RefCell<Option<String>>,
    solo: Cell<Solo>,
    rack: RefCell<(Vec<String>, Vec<String>)>,
    fail: Cell<bool>,
}

impl Store for Fake {
    fn edit(&self, f: &mut dyn FnMut(&mut ChainState) -> Result<(), String>) -> Result<ChainState, String> {
        if self.fail.get() {
            return Err("нет".into());
        }
        let mut next = self.chain.borrow().clone();
        f(&mut next)?;
        *self.chain.borrow_mut() = next.clone();
        *self.preset.borrow_mut() = None;
        Ok(next)
    }

    fn replace(&self, chain: ChainState, preset: Option<String>) -> Result<ChainState, String> {
        if self.fail.get() {
            return Err("нет".into());
        }
        *self.chain.borrow_mut() = chain.clone();
        *self.preset.borrow_mut() = preset;
        self.solo.set(Solo::default());
        Ok(chain)
    }

    fn load_preset(&self, scope: &str, name: &str) -> Result<ChainState, String> {
        let mut c = self.chain.borrow().clone();
        match (scope, name) {
            ("chain", "loud") => {
                c = ChainState::default();
                c.comp.enabled = true;
                c.mb.enabled = true;
            }
            ("mb", "four") => {
                c.mb.enabled = true;
                c.mb.count = 4;
            }
            _ => return Err(format!("нет пресета {scope}/{name}")),
        }
        *self.chain.borrow_mut() = c.clone();
        Ok(c)
    }

    fn hear_solo(&self, solo: Solo) {
        self.solo.set(solo);
    }

    fn save_rack(&self, removed: Vec<String>, all_off: Vec<String>) {
        *self.rack.borrow_mut() = (removed, all_off);
    }
}

fn start(st: &Fake) -> Session {
    let chain = st.chain.borrow().clone();
    Session::new(st, chain, Some("start".into()), None, Vec::new())
}

fn later(t: Instant, ms: u64) -> Instant {
    t + Duration::from_millis(ms)
}

fn set(s: &mut Session, st: &Fake, t: Instant, id: &'static str, key: &'static str, v: f64) {
    s.edit(st, Some(id), t, move |c| c.set_param(id, key, &serde_json::json!(v))).unwrap();
}

#[test]
fn first_start_puts_only_the_modules_that_are_on_in_the_rack() {
    let st = Fake::default();
    let s = start(&st);
    assert!(s.in_rack("nr"));
    assert!(!s.in_rack("mb"));
    assert!(st.rack.borrow().0.contains(&"mb".to_string()), "the first rack is saved");
}

#[test]
fn a_knob_drag_is_one_undo_step_and_undo_brings_it_back() {
    let st = Fake::default();
    let mut s = start(&st);
    let t = Instant::now();
    let before = s.chain().nr.amt;
    for (i, v) in [10.0, 20.0, 30.0].into_iter().enumerate() {
        set(&mut s, &st, later(t, i as u64 * 50), "nr", "amt", v);
    }
    s.tick(later(t, 1000));
    assert!(s.can_undo());
    assert!(s.step(&st, true).unwrap());
    assert_eq!(s.chain().nr.amt, before);
    assert_eq!(st.chain.borrow().nr.amt, before, "the store plays what the session shows");
    assert!(!s.step(&st, true).unwrap(), "the drag was one step");
    assert!(s.step(&st, false).unwrap());
    assert_eq!(s.chain().nr.amt, 30.0);
}

#[test]
fn undo_restores_the_rack_and_all_off() {
    let st = Fake::default();
    let mut s = start(&st);
    let t = Instant::now();
    assert_eq!(s.all_toggle(&st, t).unwrap(), AllToggle::Off(s.all_off().len()));
    s.tick(later(t, 1000));
    s.remove_module(&st, "nr", later(t, 2000)).unwrap();
    s.tick(later(t, 3000));
    assert!(!s.in_rack("nr"));

    assert!(s.step(&st, true).unwrap());
    assert!(s.in_rack("nr"), "undo puts the module back in the rack");
    assert!(!st.rack.borrow().0.contains(&"nr".to_string()), "and the rack is saved");
    assert!(s.step(&st, true).unwrap());
    assert!(s.all_off().is_empty(), "undoing «Выкл. все» forgets what it switched off");
    assert!(s.chain().nr.enabled);
}

#[test]
fn each_ab_variant_keeps_its_own_rack() {
    let st = Fake::default();
    let mut s = start(&st);
    let t = Instant::now();
    assert_eq!(s.switch_ab(&st, true, t).unwrap(), Some(true));
    s.remove_module(&st, "nr", t).unwrap();
    assert!(!s.in_rack("nr"));
    assert_eq!(s.switch_ab(&st, false, t).unwrap(), Some(false));
    assert!(s.in_rack("nr"), "A still has the denoiser");
    assert!(s.chain().nr.enabled);
    s.switch_ab(&st, true, t).unwrap();
    assert!(!s.in_rack("nr"), "B does not");
    assert_eq!(s.switch_ab(&st, true, t).unwrap(), None);
}

#[test]
fn a_preset_that_switches_a_module_on_brings_it_back_to_the_rack() {
    let st = Fake::default();
    let mut s = start(&st);
    assert!(!s.in_rack("mb"));
    s.load_chain_preset(&st, "loud", Instant::now()).unwrap();
    assert!(s.in_rack("mb"));
    assert!(!st.rack.borrow().0.contains(&"mb".to_string()));
    assert!(s.is_preset("loud"));
}

#[test]
fn solo_is_one_band_at_a_time_and_follows_the_chain() {
    let st = Fake::default();
    let mut s = start(&st);
    let t = Instant::now();
    s.add_module(&st, "mb", t).unwrap();
    s.edit(&st, Some("mb"), t, |c| c.set_param("mb", "count", &serde_json::json!(6))).unwrap();

    s.set_solo(&st, "mb", Some(5)).unwrap();
    assert_eq!(st.solo.get(), Solo { eq: None, mb: Some(5) });
    s.set_solo(&st, "eq", Some(1)).unwrap();
    assert_eq!(st.solo.get(), Solo { eq: Some(1), mb: None }, "the multiband solo stops");

    s.set_solo(&st, "mb", Some(5)).unwrap();
    s.load_module_preset(&st, "mb", "four", t).unwrap();
    assert_eq!(s.solo(), None, "band 6 is gone with four bands");
    assert_eq!(st.solo.get(), Solo::default());
    assert!(s.set_solo(&st, "mb", Some(4)).is_err());

    s.set_solo(&st, "mb", Some(3)).unwrap();
    s.edit(&st, Some("mb"), t, |c| c.set_enabled("mb", false)).unwrap();
    assert_eq!(st.solo.get(), Solo::default(), "a module switched off is not heard alone");

    s.set_solo(&st, "eq", Some(2)).unwrap();
    s.edit(&st, Some("eq"), t, |c| {
        c.eq.bands[2].on = false;
        Ok(())
    })
    .unwrap();
    assert_eq!(s.solo(), None, "a band switched off is not heard alone");

    s.set_solo(&st, "eq", Some(1)).unwrap();
    s.load_chain_preset(&st, "loud", t).unwrap();
    assert_eq!(st.solo.get(), Solo::default(), "a loaded chain starts without solo");
}

#[test]
fn a_held_solo_goes_back_to_the_band_before() {
    let st = Fake::default();
    let mut s = start(&st);
    s.set_solo(&st, "eq", Some(0)).unwrap();
    s.hold_solo(&st, "eq", 3).unwrap();
    assert_eq!(s.solo_band("eq"), Some(3));
    s.release_solo(&st, "eq").unwrap();
    assert_eq!(s.solo_band("eq"), Some(0));
    s.clear_solo(&st);
    s.hold_solo(&st, "eq", 2).unwrap();
    s.release_solo(&st, "eq").unwrap();
    assert_eq!(st.solo.get(), Solo::default());
}

#[test]
fn a_store_that_refuses_leaves_the_session_as_it_was() {
    let st = Fake::default();
    let mut s = start(&st);
    let t = Instant::now();
    set(&mut s, &st, t, "nr", "amt", 33.0);
    s.tick(later(t, 1000));
    st.fail.set(true);
    assert!(s.edit(&st, Some("nr"), t, |c| c.set_enabled("nr", false)).is_err());
    assert!(s.chain().nr.enabled);
    assert!(s.step(&st, true).is_err());
    st.fail.set(false);
    assert!(s.step(&st, true).unwrap(), "the step is still there after the failure");
    assert!(s.switch_ab(&st, true, t).unwrap().is_some());
}

#[test]
fn the_wizard_comparison_keeps_the_current_chain_as_a() {
    let st = Fake::default();
    let mut s = start(&st);
    let t = Instant::now();
    let a = s.chain().clone();
    let mut b = a.clone();
    b.exc.enabled = true;
    s.compare_in_b(&st, b.clone(), Some("Под мой голос".into()), t).unwrap();
    assert!(s.on_b());
    assert_eq!(s.chain(), &b);
    assert!(s.in_rack("exc"), "B switched the exciter on, so it is in the rack");
    s.switch_ab(&st, false, t).unwrap();
    assert_eq!(s.chain(), &a);
}

#[test]
fn latency_follows_the_dsp_at_the_real_rate() {
    let mut c = ChainState::default();
    c.nr.mode = voicechain_chainstate::NrKind::Studio;
    let at48 = c.latency_ms("nr", 48_000.0);
    let at44 = c.latency_ms("nr", 44_100.0);
    assert!((at48 - 1024.0 / 48.0).abs() < 0.01, "{at48}");
    assert!((at44 - 1024.0 / 44.1).abs() < 0.01, "{at44}: one frame is longer at 44.1 kHz");
    c.nr.mode = voicechain_chainstate::NrKind::Neural;
    assert_eq!(c.latency_ms("nr", 44_100.0), at44, "away from 48 kHz the neural mode runs as studio");
    c.nr.enabled = false;
    assert_eq!(c.latency_ms("nr", 48_000.0), 0.0);
    c.lim.look = 5.0;
    assert_eq!(c.latency_ms("lim", 48_000.0), 5.0);
}

#[test]
fn processing_order_follows_the_order_switches() {
    let mut c = ChainState::default();
    let pos = |c: &ChainState, id: &str| c.processing_order().iter().position(|x| *x == id).unwrap();
    assert!(pos(&c, "eq") < pos(&c, "comp"));
    assert!(pos(&c, "nr") < pos(&c, "gate"));
    c.post_tone = true;
    c.nr.post = true;
    assert!(pos(&c, "eq") > pos(&c, "comp"));
    assert!(pos(&c, "nr") > pos(&c, "msat") && pos(&c, "nr") < pos(&c, "sat"));
    assert_eq!(c.processing_order().len(), voicechain_chainstate::MODULES.len());
    assert_eq!(c.processing_order().last(), Some(&"lim"));
}
