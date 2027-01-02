//! Unified PhiLive Studio Design System (`PLP`, `PLD`, `PLH`, `PLR`).
//!
//! Typography:
//! - UI Regular / Bold / Display: `Google Sans Flex` + `Noto Sans SC`
//! - Telemetry / Timestamps / Numeric Inputs / Room & Network Codes: `Google Sans Code` + `Noto Sans SC`

mod theme;
mod ctx;
mod splash;

#[allow(unused_imports)]
use crate::{
    core::{BOLD_FONT, CODE_FONT},
    ext::ScaleType,
    ui::Ui,
};
use macroquad::prelude::*;


#[allow(unused_imports)]
pub use theme::*;
#[allow(unused_imports)]
use theme::*;
#[allow(unused_imports)]
pub use ctx::*;
#[allow(unused_imports)]
use ctx::*;
#[allow(unused_imports)]
pub use splash::*;
#[allow(unused_imports)]
use splash::*;
