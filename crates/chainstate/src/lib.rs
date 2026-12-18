//! The chain as the user sees and edits it: module settings in UI units, their validation,
//! built-in presets, the voice wizard's plan → chain step, and the translation to DSP params.
//! No I/O and no Tauri here, so all of it is tested on any OS.

pub mod bundle;
mod chain;
pub mod macros;
pub mod session;
mod modules;
pub mod presets;
pub mod schema;
pub mod wizard;

pub use chain::{is_module, module_ids, module_ranges, nr_latency_ms, ChainState, Solo, BREATH_MAX_DB, MODULES};
pub use modules::*;
