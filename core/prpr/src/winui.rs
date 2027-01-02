//! WinUI 3 / Fluent Design 2 UI primitives for PhiLive Studio.
//!
//! Aligned to Microsoft WinUI 3 Dark Theme & Fluent 2 specifications:
//! - Surfaces: `#202020` Mica Base, `#272727` LayerFillColorDefault, `#2D2D2D` Elevated, `#1C1C1C` Well
//! - Corner Radii: `4px` ControlCornerRadius (buttons/inputs), `6px` Cards/ListItems, `8px` OverlayCornerRadius (panes/flyouts)
//! - Elevation: Dual-edge `ControlElevationBorder` (top specular bevel + bottom depth hairline)
//! - Accent: Windows 11 Dark Blue `#4CC2FF` (fill), `#47B1E8` (hover), `#42A1D2` (pressed), `#99EBFF` (text)

mod controls;
mod primitives;
mod theme;
mod titlebar;

pub use controls::{
    draw_rect_scroll_fades, draw_tex_scroll_fades, fluent_button, fluent_button_r, fluent_pill,
    fluent_scroll_fades, fluent_scrollbar, fluent_section_header, fluent_segmented,
    fluent_textbox_frame, fluent_toggle_switch,
};
pub use primitives::{fill_round, fill_round_corners, fluent_card, mask_round_corners, stroke_round};
pub use theme::{
    WinBtnStyle, WinUiTheme, WINUI_CAPTION_W, WINUI_CARD_RADIUS, WINUI_CTRL_RADIUS,
    WINUI_OVERLAY_RADIUS, WINUI_TITLEBAR_H,
};
pub use titlebar::draw_winui_titlebar;
