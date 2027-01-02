//! WinUI 3 / Fluent Design 2 Dark Theme color tokens, metrics, and button styles.

use macroquad::prelude::Color;

pub const WINUI_TITLEBAR_H: f32 = 40.0;
pub const WINUI_CAPTION_W: f32 = 46.0;
pub const WINUI_CTRL_RADIUS: f32 = 4.0;
pub const WINUI_CARD_RADIUS: f32 = 6.0;
pub const WINUI_OVERLAY_RADIUS: f32 = 8.0;

/// Official WinUI 3 Dark Mode (Mica / Layer / Card / Control Fill) design tokens.
pub struct WinUiTheme;

impl WinUiTheme {
    // SolidBackgroundFillColorBase & Layered Neutral Charcoal surfaces (Windows 11 Dark)
    pub const MICA_BASE: Color = Color::new(0.1255, 0.1255, 0.1255, 1.0); // #202020
    pub const MICA_ALT: Color = Color::new(0.1098, 0.1098, 0.1098, 1.0); // #1C1C1C
    pub const LAYER_DEFAULT: Color = Color::new(0.1529, 0.1529, 0.1529, 0.98); // #272727
    pub const LAYER_ELEVATED: Color = Color::new(0.1765, 0.1765, 0.1765, 0.98); // #2D2D2D
    pub const CARD_SOLID: Color = Color::new(0.1686, 0.1686, 0.1686, 0.96); // #2B2B2B
    pub const CARD_BG: Color = Color::new(1.0, 1.0, 1.0, 0.0512); // CardBackgroundFillColorDefault
    pub const CARD_BG_HOVER: Color = Color::new(1.0, 1.0, 1.0, 0.0837);
    pub const CARD_BG_SELECTED: Color = Color::new(1.0, 1.0, 1.0, 0.0605); // SubtleFillColorSecondary
    pub const FLYOUT_BG: Color = Color::new(0.1725, 0.1725, 0.1725, 0.99); // #2C2C2C
    pub const WELL_BG: Color = Color::new(0.0980, 0.0980, 0.0980, 1.0); // #191919 recessed track/well

    // Control fills (WinUI 3 ControlFillColor*)
    pub const CTRL_REST: Color = Color::new(1.0, 1.0, 1.0, 0.0605);
    pub const CTRL_HOVER: Color = Color::new(1.0, 1.0, 1.0, 0.0837);
    pub const CTRL_PRESSED: Color = Color::new(1.0, 1.0, 1.0, 0.0326);
    pub const CTRL_DISABLED: Color = Color::new(1.0, 1.0, 1.0, 0.0419);
    pub const SUBTLE_HOVER: Color = Color::new(1.0, 1.0, 1.0, 0.0605);

    // TextBox / AutoSuggestBox fills
    pub const INPUT_REST: Color = Color::new(1.0, 1.0, 1.0, 0.0605);
    pub const INPUT_HOVER: Color = Color::new(1.0, 1.0, 1.0, 0.0837);
    pub const INPUT_FOCUS: Color = Color::new(0.1176, 0.1176, 0.1176, 1.0); // #1E1E1E

    // Strokes (WinUI 3 ControlStrokeColor* / SurfaceStrokeColor* / DividerStrokeColor*)
    pub const STROKE_SURFACE: Color = Color::new(1.0, 1.0, 1.0, 0.065);
    pub const STROKE_CARD: Color = Color::new(1.0, 1.0, 1.0, 0.052);
    pub const STROKE_CTRL: Color = Color::new(1.0, 1.0, 1.0, 0.062);
    pub const STROKE_CTRL_TOP: Color = Color::new(1.0, 1.0, 1.0, 0.036);
    pub const STROKE_DIVIDER: Color = Color::new(1.0, 1.0, 1.0, 0.075);
    pub const STROKE_STRONG: Color = Color::new(1.0, 1.0, 1.0, 0.16);

    // Windows 11 Dark Accent Blue (#4CC2FF / #47B1E8 / #42A1D2 / #99EBFF)
    pub const ACCENT: Color = Color::new(0.2980, 0.7608, 1.0, 1.0); // #4CC2FF
    pub const ACCENT_TEXT: Color = Color::new(0.6000, 0.9216, 1.0, 1.0); // #99EBFF
    pub const ACCENT_FILL: Color = Color::new(0.2980, 0.7608, 1.0, 1.0); // #4CC2FF
    pub const ACCENT_FILL_HOVER: Color = Color::new(0.2784, 0.6941, 0.9098, 1.0); // #47B1E8
    pub const ACCENT_FILL_PRESSED: Color = Color::new(0.2588, 0.6314, 0.8235, 1.0); // #42A1D2
    pub const ACCENT_TEXT_ON_FILL: Color = Color::new(0.0, 0.0, 0.0, 0.92);
    pub const ACCENT_SOFT: Color = Color::new(0.2980, 0.7608, 1.0, 0.16);
    pub const ACCENT_STROKE: Color = Color::new(0.2980, 0.7608, 1.0, 0.48);

    // Semantic colors (WinUI 3 SystemFillColor*)
    pub const SUCCESS: Color = Color::new(0.4235, 0.7961, 0.3725, 1.0); // #6CCB5F
    pub const SUCCESS_FILL: Color = Color::new(0.18, 0.62, 0.40, 0.96);
    pub const SUCCESS_FILL_HOVER: Color = Color::new(0.21, 0.69, 0.45, 0.98);
    pub const CAUTION: Color = Color::new(0.9882, 0.8824, 0.0, 1.0); // #FCE100
    pub const AMBER: Color = Color::new(0.99, 0.76, 0.22, 1.0);
    pub const CRITICAL: Color = Color::new(1.0, 0.6000, 0.6431, 1.0); // #FF99A4
    pub const ROSE: Color = Color::new(0.96, 0.32, 0.42, 1.0);

    // Typography (WinUI 3 TextFillColor*)
    pub const TEXT_PRIMARY: Color = Color::new(1.0, 1.0, 1.0, 1.0);
    pub const TEXT_SECONDARY: Color = Color::new(1.0, 1.0, 1.0, 0.786);
    pub const TEXT_TERTIARY: Color = Color::new(1.0, 1.0, 1.0, 0.544);
    pub const TEXT_DISABLED: Color = Color::new(1.0, 1.0, 1.0, 0.363);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WinBtnStyle {
    Standard,
    Accent,
    Toggled,
    Subtle,
    Success,
}
