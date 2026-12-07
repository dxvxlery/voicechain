//! The chain as the user sees and edits it: module settings in UI units, their validation,
//! built-in presets, the voice wizard's plan → chain step, and the translation to DSP params.
//! No I/O and no Tauri here, so all of it is tested on any OS.

pub mod bundle;
mod chain;
mod modules;
pub mod presets;
pub mod schema;
pub mod wizard;

pub use chain::{is_module, module_ids, module_ranges, ChainState, Solo, MODULES};
pub use modules::*;
