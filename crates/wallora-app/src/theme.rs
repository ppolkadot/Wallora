use iced::font::{Family, Weight};
use iced::gradient::Linear;
use iced::theme::Palette;
use iced::widget::{
    button, container, progress_bar, rule, scrollable, slider, text_input, toggler,
};
use iced::{Background, Border, Color, Font, Radians, Shadow, Theme, Vector};
use wallora_core::domain::BackdropMode;

pub const FONT_REGULAR: Font = Font {
    family: Family::Name("Salted Flutters Polaris"),
    weight: Weight::Normal,
    stretch: iced::font::Stretch::Normal,
    style: iced::font::Style::Normal,
};

pub const FONT_MEDIUM: Font = Font {
    family: Family::Name("Salted Flutters Polaris"),
    weight: Weight::Medium,
    stretch: iced::font::Stretch::Normal,
    style: iced::font::Style::Normal,
};

pub const FONT_SEMIBOLD: Font = Font {
    family: Family::Name("Salted Flutters Polaris"),
    weight: Weight::Semibold,
    stretch: iced::font::Stretch::Normal,
    style: iced::font::Style::Normal,
};

/// Largest text size, in logical pixels, that counts as small text.
pub const SMALL_TEXT_MAX_PX: u32 = 12;

/// Weight rule: text of 12 px or less is Semibold, which stays legible at that size; larger
/// text keeps the `larger` weight (13 px labels Medium, body Regular, headings Semibold).
pub fn font_for_size(size: u32, larger: Font) -> Font {
    if size <= SMALL_TEXT_MAX_PX {
        FONT_SEMIBOLD
    } else {
        larger
    }
}

/// Wallora Clear Glass: neutral material borrows color from the displayed art.
/// Cool blue marks an action or selection; keep wide reading surfaces neutral.
pub mod palette {
    use iced::Color;

    pub const CANVAS: Color = Color::from_rgb8(0x15, 0x15, 0x17);
    #[allow(dead_code)]
    pub const SIDEBAR: Color = Color::from_rgb8(0x20, 0x20, 0x23);
    pub const SURFACE: Color = Color::from_rgb8(0x22, 0x22, 0x25);
    pub const SURFACE_RAISED: Color = Color::from_rgb8(0x30, 0x30, 0x34);
    #[allow(dead_code)]
    pub const SURFACE_SHEET: Color = Color::from_rgb8(0x26, 0x26, 0x29);
    #[allow(dead_code)]
    pub const TRACK_RECESSED: Color = Color::from_rgb8(0x19, 0x19, 0x1B);
    pub const SCRIM_HUD: Color = Color {
        r: 10.0 / 255.0,
        g: 10.0 / 255.0,
        b: 14.0 / 255.0,
        a: 0.88,
    };
    pub const MUTED: Color = Color::from_rgb8(0x64, 0x64, 0x67);
    pub const BORDER_SUBTLE: Color = Color {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 0.10,
    };
    pub const BORDER_SPECULAR: Color = Color {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 0.20,
    };
    pub const BORDER_ESSENTIAL: Color = Color::from_rgb8(0x8F, 0x8E, 0x91);
    pub const TEXT_SECONDARY: Color = Color::from_rgb8(0xC4, 0xC3, 0xC6);
    /// Placeholder ink: clearly dimmer than typed text (`TEXT_PRIMARY`) and the secondary labels
    /// beside the field, yet still at least 4.5:1 over the input well.
    pub const PLACEHOLDER: Color = Color::from_rgb8(0xA7, 0xA6, 0xA9);
    pub const TEXT_PRIMARY: Color = Color::from_rgb8(0xF5, 0xF4, 0xF2);
    pub const ACCENT: Color = Color::from_rgb8(0x6C, 0xAB, 0xFF);
    pub const ACCENT_HOVER: Color = Color::from_rgb8(0x98, 0xC5, 0xFF);
    pub const PRIMARY_FILL: Color = Color::from_rgb8(0x00, 0x71, 0xE3);
    pub const PRIMARY_HOVER: Color = Color::from_rgb8(0x00, 0x66, 0xCC);
    pub const PRIMARY_PRESSED: Color = Color::from_rgb8(0x00, 0x54, 0xB4);
    pub const PRIMARY_INK: Color = Color::WHITE;
    pub const WARNING: Color = Color::from_rgb(
        0xFF as f32 / 255.0,
        0xD6 as f32 / 255.0,
        0x0A as f32 / 255.0,
    );
    pub const DANGER: Color = Color::from_rgb(
        0xFF as f32 / 255.0,
        0x45 as f32 / 255.0,
        0x3A as f32 / 255.0,
    );
    pub const ERROR_TEXT: Color = Color::from_rgb(
        0xFF as f32 / 255.0,
        0x8A as f32 / 255.0,
        0x80 as f32 / 255.0,
    );
    pub const SUCCESS: Color = Color::from_rgb(
        0x32 as f32 / 255.0,
        0xD7 as f32 / 255.0,
        0x4B as f32 / 255.0,
    );

    pub const TRAFFIC_CLOSE: Color = Color::from_rgb(
        0xFF as f32 / 255.0,
        0x5F as f32 / 255.0,
        0x57 as f32 / 255.0,
    );
    pub const TRAFFIC_MIN: Color = Color::from_rgb(
        0xFE as f32 / 255.0,
        0xBC as f32 / 255.0,
        0x2E as f32 / 255.0,
    );
    pub const TRAFFIC_MAX: Color = Color::from_rgb(
        0x28 as f32 / 255.0,
        0xC8 as f32 / 255.0,
        0x40 as f32 / 255.0,
    );

    // macOS window controls are flat: one opaque fill, one opaque hue-shifted 0.5 px rim, and a
    // flat glyph shown only while the pointer is over the group. Values follow the measured
    // Big Sur..Tahoe hex table.
    pub const TRAFFIC_CLOSE_RIM: Color = Color::from_rgb8(0xE0, 0x46, 0x3E);
    pub const TRAFFIC_MIN_RIM: Color = Color::from_rgb8(0xDE, 0xA1, 0x23);
    pub const TRAFFIC_MAX_RIM: Color = Color::from_rgb8(0x1A, 0xAB, 0x29);
    pub const TRAFFIC_CLOSE_GLYPH: Color = Color::from_rgb8(0x46, 0x08, 0x04);
    pub const TRAFFIC_MIN_GLYPH: Color = Color::from_rgb8(0x90, 0x59, 0x1D);
    pub const TRAFFIC_MAX_GLYPH: Color = Color::from_rgb8(0x2A, 0x62, 0x18);

    // Pressed: fill and rim at 0.80 of the active value, glyph darkened further.
    pub const TRAFFIC_CLOSE_PRESSED: Color = Color::from_rgb8(0xCC, 0x4C, 0x46);
    pub const TRAFFIC_MIN_PRESSED: Color = Color::from_rgb8(0xCB, 0x96, 0x25);
    pub const TRAFFIC_MAX_PRESSED: Color = Color::from_rgb8(0x20, 0xA0, 0x33);
    pub const TRAFFIC_CLOSE_PRESSED_RIM: Color = Color::from_rgb8(0xB3, 0x38, 0x32);
    pub const TRAFFIC_MIN_PRESSED_RIM: Color = Color::from_rgb8(0xB2, 0x81, 0x1C);
    pub const TRAFFIC_MAX_PRESSED_RIM: Color = Color::from_rgb8(0x15, 0x89, 0x21);
    pub const TRAFFIC_CLOSE_PRESSED_GLYPH: Color = Color::from_rgb8(0x26, 0x04, 0x02);
    pub const TRAFFIC_MIN_PRESSED_GLYPH: Color = Color::from_rgb8(0x53, 0x2A, 0x0A);
    pub const TRAFFIC_MAX_PRESSED_GLYPH: Color = Color::from_rgb8(0x11, 0x31, 0x07);

    // Inactive window (and disabled button): all three discs turn the same flat grey.
    pub const TRAFFIC_INACTIVE: Color = Color::from_rgb8(0x4A, 0x4A, 0x4D);
    pub const TRAFFIC_INACTIVE_RIM: Color = Color::from_rgb8(0x58, 0x58, 0x5B);
}

/// Geometry (logical pixels), opacities and colors for the native Windows material path.
/// DWM provides the backdrop; Wallora draws neutral and status-tinted reading surfaces.
pub mod glass {
    // Geometry.
    pub const RADIUS_SHEET: f32 = 18.0;
    pub const RADIUS_PANEL: f32 = 16.0;
    pub const RADIUS_CARD: f32 = 14.0;
    pub const RADIUS_CONTROL: f32 = 999.0;
    /// Gap between floating chrome and the window edge.
    pub const FLOAT_INSET: f32 = 10.0;
    /// Shared leading edge for page titles, gallery tiles and pane contents.
    pub const PANE_INSET: f32 = 10.0;
    /// Radius of a child nested inside a rounded parent so the corners stay concentric.
    pub const fn concentric_radius(parent: f32, padding: f32) -> f32 {
        let radius = parent - padding;
        if radius < 6.0 { 6.0 } else { radius }
    }

    /// Sheets (Spotlight, filters, hub) carry dense text over arbitrary gallery tiles, so the
    /// body stays this opaque at minimum even in glass mode.
    pub const SHEET_BODY_ALPHA: f32 = 0.975;
    /// Sheets darken their body toward this ink so secondary text keeps AA on any palette.
    pub const SHEET_TINT: iced::Color = iced::Color {
        r: 0.025,
        g: 0.025,
        b: 0.028,
        a: 1.0,
    };
    pub const SHEET_TINT_STRENGTH: f32 = 0.42;
    /// Toasts float over tiles and status text, so they stay mostly opaque too.
    pub const HUD_BODY_ALPHA: f32 = 0.965;
    /// Body opacity of a floating overlay whose backdrop is really blurred. Dense text still
    /// reads at 4.5:1 over the brightest tile because the blurred pixels sit under this tint.
    pub const BLUR_BODY_ALPHA: f32 = 0.93;
    /// Reach of the in-app backdrop blur, in logical pixels.
    pub const BLUR_RADIUS: f32 = 24.0;
    /// Scrim dimming the shell under a sheet.
    pub const SCRIM_ALPHA: f32 = 0.34;

    /// One Iced shadow per material, not synthetic ambient/contact shader layers.
    pub type Shadows = iced::Shadow;
    const fn shadow(alpha: f32, down: f32, blur: f32) -> Shadows {
        iced::Shadow {
            color: iced::Color {
                a: alpha,
                ..iced::Color::BLACK
            },
            offset: iced::Vector::new(0.0, down),
            blur_radius: blur,
        }
    }
    pub const SHADOW_CARD: Shadows = shadow(0.16, 2.0, 6.0);
    pub const SHADOW_PANEL: Shadows = shadow(0.22, 5.0, 16.0);
    pub const SHADOW_CAPSULE: Shadows = shadow(0.18, 2.0, 8.0);
    pub const SHADOW_SHEET: Shadows = shadow(0.35, 8.0, 24.0);
    /// Tint strength for status colour on toasts.
    pub const TINT_STATUS_STRENGTH: f32 = 0.18;

    /// Opacity of the root ambient layer when the window surface is truly translucent. The
    /// rail gaps and gallery canvas see the DWM material through this layer alone.
    pub const AMBIENT_ALPHA_DWM: f32 = 0.60;
    /// Minimum text-bearing tint over the ambient layer, allowing a white DWM backdrop.
    pub const NATIVE_PANEL_ALPHA: f32 = 0.85;
    /// Standalone captions and status strips may sit directly over bright content.
    pub const TEXT_TINT_ALPHA: f32 = 0.91;
    // Quad-glass for controls that live inside a glass parent (no glass on glass). Colours are
    // sRGB with straight alpha.
    pub const CONTROL_FILL_IDLE: f32 = 0.10;
    pub const CONTROL_FILL_HOVER: f32 = 0.19;
    pub const CONTROL_FILL_PRESSED: f32 = 0.27;
    pub const CONTROL_FILL_DISABLED: f32 = 0.04;
    pub const CONTROL_STROKE_IDLE: f32 = 0.13;
    pub const CONTROL_STROKE_HOVER: f32 = 0.24;
}

/// How the shell renders its surfaces. Resolved from preferences and OS state, see
/// [`GlassAppearance::resolve`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GlassMode {
    /// A confirmed alpha-capable surface over an accepted native DWM backdrop.
    #[default]
    Glass,
    /// Near opaque frosted panels: `BackdropMode::Solid` or the OS has transparency effects off.
    Frosted,
    /// Opaque palette panels with hard borders: Windows high contrast.
    Solid,
}

/// Raw inputs of the appearance matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlassInputs {
    pub backdrop_mode: BackdropMode,
    /// `apply_window_vibrancy` reported a translucent DWM backdrop.
    pub vibrancy_applied: bool,
    /// The wgpu swapchain composite alpha is opaque, so a transparent clear would be black.
    pub surface_opaque: bool,
    /// Windows "Transparency effects" setting.
    pub system_transparency: bool,
    pub system_high_contrast: bool,
    pub reduce_motion: bool,
    /// `WALLORA_GLASS_OFF=1` kill switch.
    pub force_frosted: bool,
}

impl Default for GlassInputs {
    fn default() -> Self {
        Self {
            backdrop_mode: BackdropMode::Acrylic,
            vibrancy_applied: false,
            surface_opaque: false,
            system_transparency: true,
            system_high_contrast: false,
            reduce_motion: false,
            force_frosted: false,
        }
    }
}

/// Resolved surface appearance threaded through the chrome builders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GlassAppearance {
    pub mode: GlassMode,
    /// A translucent window surface really is present, so DWM tints through the ambient layer.
    pub dwm_active: bool,
    pub reduce_motion: bool,
    pub high_contrast: bool,
}

impl GlassAppearance {
    /// Resolves the appearance matrix.
    ///
    /// | condition | mode | notes |
    /// |---|---|---|
    /// | Windows high contrast | `Solid` | opaque panels, hard borders, no motion |
    /// | `BackdropMode::Solid`, OS transparency off, kill switch | `Frosted` | ambient opaque |
    /// | rejected DWM / unknown or opaque renderer | `Frosted` | flat opaque fallback |
    /// | accepted DWM and translucent renderer | `Glass` | native system material |
    pub fn resolve(inputs: GlassInputs) -> Self {
        let mode = if inputs.system_high_contrast {
            GlassMode::Solid
        } else if inputs.backdrop_mode == BackdropMode::Solid
            || !inputs.system_transparency
            || inputs.force_frosted
            || !inputs.vibrancy_applied
            || inputs.surface_opaque
        {
            GlassMode::Frosted
        } else {
            GlassMode::Glass
        };
        Self {
            mode,
            dwm_active: mode == GlassMode::Glass
                && inputs.vibrancy_applied
                && !inputs.surface_opaque,
            reduce_motion: inputs.reduce_motion || inputs.system_high_contrast,
            high_contrast: inputs.system_high_contrast,
        }
    }

    /// Whether the window clear colour may be transparent.
    pub const fn app_background_color(self) -> Color {
        if self.is_solid() || self.high_contrast {
            hc::FACE
        } else if self.dwm_active {
            Color::TRANSPARENT
        } else {
            palette::CANVAS
        }
    }

    /// Opacity of the root ambient layer.
    pub const fn ambient_alpha(self) -> f32 {
        if self.dwm_active {
            glass::AMBIENT_ALPHA_DWM
        } else {
            1.0
        }
    }

    pub const fn is_solid(self) -> bool {
        matches!(self.mode, GlassMode::Solid)
    }

    /// Whether a wallpaper preview may use its decorative shader. The shell itself
    /// always uses quads; this predicate cannot enable simulated desktop glass.
    pub const fn shader_chrome(self) -> bool {
        matches!(self.mode, GlassMode::Glass)
    }
}

/// Windows "High Contrast Black" semantics: pure black faces, white ink and borders, cyan for the
/// selected or hot item (with black ink on it), yellow for the primary action and green for
/// disabled text. Used instead of the glass look whenever Windows reports high contrast.
pub mod hc {
    use iced::Color;

    pub const FACE: Color = Color::BLACK;
    pub const TEXT: Color = Color::WHITE;
    pub const HIGHLIGHT: Color = Color::from_rgb(
        0x1A as f32 / 255.0,
        0xEB as f32 / 255.0,
        0xFF as f32 / 255.0,
    );
    pub const HIGHLIGHT_TEXT: Color = Color::BLACK;
    pub const HOTLIGHT: Color = Color::from_rgb(1.0, 1.0, 0.0);
    pub const DISABLED: Color = Color::from_rgb(
        0x3F as f32 / 255.0,
        0xF2 as f32 / 255.0,
        0x3F as f32 / 255.0,
    );
}

/// Theme used while Windows high contrast is on. Its palette marks it for [`is_high_contrast`].
pub fn wallora_high_contrast_theme() -> Theme {
    Theme::custom(
        "Wallora High Contrast".to_string(),
        Palette {
            background: hc::FACE,
            text: hc::TEXT,
            primary: hc::HIGHLIGHT,
            success: hc::DISABLED,
            warning: hc::HOTLIGHT,
            danger: hc::HOTLIGHT,
        },
    )
}

/// Whether `theme` is [`wallora_high_contrast_theme`]; style functions switch to opaque faces,
/// hard borders and the [`hc`] colours.
pub fn is_high_contrast(theme: &Theme) -> bool {
    theme.palette().primary == hc::HIGHLIGHT
}

fn hc_container(border_color: Color, border_width: f32, radius: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(hc::FACE)),
        border: Border {
            radius: radius.into(),
            width: border_width,
            color: border_color,
        },
        ..Default::default()
    }
}

/// Border colour a card keeps under high contrast: semantic (warning/error) colours stay, the
/// translucent hairlines become white.
fn hc_border(color: Color) -> Color {
    if color.a >= 0.9 && color != palette::MUTED {
        color
    } else {
        hc::TEXT
    }
}

fn hc_button(
    theme: &Theme,
    active: bool,
    status: button::Status,
    radius: f32,
    idle_transparent: bool,
) -> button::Style {
    let base = button::secondary(theme, status);
    let (background, text_color, border_color) = match status {
        button::Status::Disabled => (hc::FACE, hc::DISABLED, hc::DISABLED),
        button::Status::Hovered | button::Status::Pressed => {
            (hc::HIGHLIGHT, hc::HIGHLIGHT_TEXT, hc::TEXT)
        }
        button::Status::Active if active => (hc::HIGHLIGHT, hc::HIGHLIGHT_TEXT, hc::TEXT),
        button::Status::Active => (hc::FACE, hc::TEXT, hc::TEXT),
    };
    let quiet = idle_transparent && !active && matches!(status, button::Status::Active);
    button::Style {
        background: Some(Background::Color(if quiet {
            Color::TRANSPARENT
        } else {
            background
        })),
        text_color,
        border: Border {
            radius: radius.into(),
            // The selected item is told apart from a merely hot one by a heavier outline.
            width: if quiet {
                0.0
            } else if active {
                3.0
            } else {
                2.0
            },
            color: border_color,
        },
        shadow: Shadow::default(),
        ..base
    }
}

pub fn wallora_theme() -> Theme {
    Theme::custom(
        "Wallora Clear Glass".to_string(),
        Palette {
            background: palette::CANVAS,
            text: palette::TEXT_PRIMARY,
            primary: palette::ACCENT,
            success: palette::SUCCESS,
            warning: palette::WARNING,
            danger: palette::DANGER,
        },
    )
}

fn vertical_sheen(top: Color, bottom: Color) -> Background {
    Background::Gradient(
        Linear::new(Radians(std::f32::consts::PI))
            .add_stop(0.0, top)
            .add_stop(1.0, bottom)
            .into(),
    )
}

/// Neutral translucent fill used by quad-glass cards and controls (sRGB, straight alpha).
fn glass_fill(alpha: f32) -> Color {
    Color {
        r: 0.53,
        g: 0.53,
        b: 0.55,
        a: alpha,
    }
}

/// Card body fill: the same graphite hue as [`glass_fill`] but deeper, so secondary text keeps AA
/// (at least 4.5:1, measured about 5.5:1) on a card even over the brightest ambient colour.
fn glass_card_fill(alpha: f32) -> Color {
    Color {
        r: 0.26,
        g: 0.26,
        b: 0.28,
        a: alpha,
    }
}

/// Neutral hairline used for quad-glass strokes.
fn glass_stroke(alpha: f32) -> Color {
    Color {
        r: 0.97,
        g: 0.97,
        b: 0.98,
        a: alpha,
    }
}

/// Recessed quad-glass: darker than its parent so inputs and tracks read as wells.
fn glass_recess(alpha: f32) -> Color {
    Color {
        r: 0.025,
        g: 0.025,
        b: 0.028,
        a: alpha,
    }
}

const CARD_FILL_TOP: f32 = 0.28;
const CARD_FILL_BOTTOM: f32 = 0.24;

/// Translucent content card. Cards are content, not navigation, so they stay quad-glass (no
/// shader) and keep text on a near-dark body.
fn glass_card_container(
    radius: f32,
    border_width: f32,
    border_color: Color,
) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        if is_high_contrast(theme) {
            return hc_container(hc_border(border_color), border_width.max(2.0), radius);
        }
        glass_card_style(radius, border_width, border_color)
    }
}

fn glass_card_style(radius: f32, border_width: f32, border_color: Color) -> container::Style {
    container::Style {
        background: Some(vertical_sheen(
            glass_card_fill(CARD_FILL_TOP),
            glass_card_fill(CARD_FILL_BOTTOM),
        )),
        border: Border {
            radius: radius.into(),
            width: border_width,
            color: border_color,
        },
        shadow: Shadow {
            color: Color {
                a: 0.12,
                ..Color::BLACK
            },
            offset: Vector::new(0.0, 2.0),
            blur_radius: 6.0,
        },
        ..Default::default()
    }
}

/// Tints flat text regions while leaving neighbouring gallery pixels on the ambient layer.
pub fn reading_tint_style(native_backdrop: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        if native_backdrop {
            container::Style::default().background(Color {
                a: glass::TEXT_TINT_ALPHA,
                ..palette::CANVAS
            })
        } else {
            container::Style::default()
        }
    }
}

pub fn reading_pane_style(native_backdrop: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| {
        let style = container::Style::default().border(iced::border::rounded(glass::RADIUS_CARD));
        if native_backdrop {
            style.background(Color {
                a: glass::NATIVE_PANEL_ALPHA,
                ..palette::CANVAS
            })
        } else {
            style
        }
    }
}

/// Recessed quad-glass well for inputs, keycaps and stat tiles inside a glass parent.
pub fn recessed_style(radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        if is_high_contrast(theme) {
            return hc_container(hc::TEXT, 1.0, radius);
        }
        container::Style {
            background: Some(Background::Color(glass_recess(0.34))),
            border: Border {
                radius: radius.into(),
                width: 1.0,
                color: glass_stroke(0.10),
            },
            ..Default::default()
        }
    }
}

pub fn bento_card_style() -> impl Fn(&Theme) -> container::Style {
    glass_card_container(glass::RADIUS_CARD, 1.0, glass_stroke(0.13))
}

/// Content style of a sheet card. The glass itself (body, rim, shadow) is drawn by the
/// `GlassPanel` the shell wraps around every overlay card, so the card paints nothing.
pub fn floating_sheet_style() -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style::default()
}

pub fn segmented_track_style() -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        if is_high_contrast(theme) {
            return hc_container(hc::TEXT, 2.0, 11.0);
        }
        container::Style {
            background: Some(Background::Color(glass_recess(0.30))),
            border: Border {
                radius: 11.0.into(),
                width: 1.0,
                color: glass_stroke(0.10),
            },
            ..Default::default()
        }
    }
}

pub fn segmented_item_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        if is_high_contrast(theme) {
            return hc_button(theme, active, status, 8.0, true);
        }
        let base = button::secondary(theme, status);
        let bg = match (active, status) {
            (true, button::Status::Pressed) => glass_fill(glass::CONTROL_FILL_PRESSED),
            (true, _) => glass_fill(0.40),
            (false, button::Status::Hovered) => glass_fill(glass::CONTROL_FILL_IDLE),
            (false, button::Status::Pressed) => glass_fill(glass::CONTROL_FILL_HOVER),
            (false, _) => Color::TRANSPARENT,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active {
                palette::TEXT_PRIMARY
            } else {
                palette::TEXT_SECONDARY
            },
            border: Border {
                radius: 8.0.into(),
                width: if active { 1.0 } else { 0.0 },
                color: if active {
                    glass_stroke(0.20)
                } else {
                    Color::TRANSPARENT
                },
            },
            shadow: if active {
                Shadow {
                    color: Color {
                        a: 0.17,
                        ..Color::BLACK
                    },
                    offset: Vector::new(0.0, 1.0),
                    blur_radius: 2.0,
                }
            } else {
                Shadow::default()
            },
            ..base
        }
    }
}

pub fn sidebar_item_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        if is_high_contrast(theme) {
            return hc_button(theme, active, status, 8.0, true);
        }
        let base = button::secondary(theme, status);
        let bg = match (active, status) {
            (true, button::Status::Hovered) => Color {
                a: 0.22,
                ..palette::ACCENT
            },
            (true, _) => Color {
                a: 0.16,
                ..palette::ACCENT
            },
            (false, button::Status::Hovered) => glass_fill(glass::CONTROL_FILL_IDLE),
            (false, button::Status::Pressed) => glass_fill(glass::CONTROL_FILL_HOVER),
            (false, _) => Color::TRANSPARENT,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active {
                palette::TEXT_PRIMARY
            } else {
                palette::TEXT_SECONDARY
            },
            border: Border {
                radius: 8.0.into(),
                width: if active { 1.0 } else { 0.0 },
                color: if active {
                    Color {
                        a: 0.30,
                        ..palette::ACCENT
                    }
                } else {
                    Color::TRANSPARENT
                },
            },
            shadow: Shadow::default(),
            ..base
        }
    }
}

/// Primary CTA style reserved exclusively for top-level committing actions (`Search`, `Save original`,
/// `Sign in`, `Apply`). Claws blue carries white ink; the lighter accent is for UI marks.
pub fn primary_button_style() -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        if is_high_contrast(theme) {
            // The committing action keeps its own hue (hot-light yellow) so it stays the one
            // thing that is not just white-on-black.
            let mut style = hc_button(theme, false, status, 999.0, false);
            if matches!(status, button::Status::Active) {
                style.background = Some(Background::Color(hc::HOTLIGHT));
                style.text_color = hc::HIGHLIGHT_TEXT;
            }
            return style;
        }
        let base = button::primary(theme, status);
        let disabled = matches!(status, button::Status::Disabled);
        let hue = match status {
            button::Status::Hovered => palette::PRIMARY_HOVER,
            button::Status::Pressed => palette::PRIMARY_PRESSED,
            button::Status::Disabled | button::Status::Active => palette::PRIMARY_FILL,
        };
        let background = if disabled {
            Background::Color(glass_fill(glass::CONTROL_FILL_PRESSED))
        } else {
            // The primary action must remain readable over every wallpaper, including white.
            Background::Color(hue)
        };
        button::Style {
            background: Some(background),
            text_color: if disabled {
                palette::TEXT_SECONDARY
            } else {
                palette::PRIMARY_INK
            },
            border: Border {
                radius: 999.0.into(),
                width: 1.0,
                color: if disabled {
                    glass_stroke(glass::CONTROL_STROKE_IDLE)
                } else {
                    Color {
                        a: 0.20,
                        ..Color::WHITE
                    }
                },
            },
            shadow: if disabled {
                Shadow::default()
            } else {
                Shadow {
                    color: Color {
                        a: 0.19,
                        ..Color::BLACK
                    },
                    offset: Vector::new(0.0, 1.0),
                    blur_radius: 3.0,
                }
            },
            ..base
        }
    }
}

/// Secondary action treatment with translucent glass surface and subtle hairline border.
pub fn secondary_button_style() -> impl Fn(&Theme, button::Status) -> button::Style {
    pill_button_style(false)
}

/// Selected vs secondary capsule control treatment for navigation tabs, filter pills, and toggles.
pub fn pill_button_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        if is_high_contrast(theme) {
            return hc_button(theme, active, status, glass::RADIUS_CONTROL, false);
        }
        let base = button::secondary(theme, status);
        let bg = match (active, status) {
            (true, button::Status::Disabled) => glass_fill(glass::CONTROL_FILL_DISABLED),
            (true, button::Status::Hovered) => glass_fill(0.44),
            (true, button::Status::Pressed) => glass_fill(0.49),
            (true, button::Status::Active) => glass_fill(0.36),
            (false, button::Status::Hovered) => glass_fill(glass::CONTROL_FILL_HOVER),
            (false, button::Status::Pressed) => glass_fill(glass::CONTROL_FILL_PRESSED),
            (false, button::Status::Disabled) => glass_fill(glass::CONTROL_FILL_DISABLED),
            (false, button::Status::Active) => glass_fill(glass::CONTROL_FILL_IDLE),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if matches!(status, button::Status::Disabled) {
                palette::TEXT_SECONDARY
            } else {
                palette::TEXT_PRIMARY
            },
            border: Border {
                radius: glass::RADIUS_CONTROL.into(),
                width: 1.0,
                color: if active {
                    glass_stroke(0.44)
                } else if matches!(status, button::Status::Hovered | button::Status::Pressed) {
                    glass_stroke(glass::CONTROL_STROKE_HOVER)
                } else {
                    glass_stroke(glass::CONTROL_STROKE_IDLE)
                },
            },
            shadow: Shadow::default(),
            ..base
        }
    }
}

pub fn ghost_icon_button_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        if is_high_contrast(theme) {
            return hc_button(theme, active, status, 10.0, true);
        }
        let base = button::secondary(theme, status);
        let bg = match (active, status) {
            (true, _) => Color {
                a: 0.20,
                ..palette::ACCENT
            },
            (false, button::Status::Hovered) => glass_fill(glass::CONTROL_FILL_HOVER),
            (false, button::Status::Pressed) => glass_fill(glass::CONTROL_FILL_PRESSED),
            (false, _) => Color::TRANSPARENT,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if active {
                palette::ACCENT
            } else {
                palette::TEXT_PRIMARY
            },
            border: Border {
                radius: 10.0.into(),
                width: if active { 1.0 } else { 0.0 },
                color: if active {
                    Color {
                        a: 0.50,
                        ..palette::ACCENT
                    }
                } else {
                    Color::TRANSPARENT
                },
            },
            shadow: Shadow::default(),
            ..base
        }
    }
}

pub fn destructive_button_style() -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        if is_high_contrast(theme) {
            let mut style = hc_button(theme, false, status, glass::RADIUS_CONTROL, false);
            if matches!(status, button::Status::Active) {
                style.text_color = palette::ERROR_TEXT;
                style.border.color = palette::ERROR_TEXT;
            }
            return style;
        }
        let base = button::secondary(theme, status);
        let bg = match status {
            button::Status::Hovered => Color {
                a: 0.24,
                ..palette::DANGER
            },
            button::Status::Pressed => Color {
                a: 0.32,
                ..palette::DANGER
            },
            button::Status::Disabled => glass_recess(0.34),
            button::Status::Active => Color {
                a: 0.14,
                ..palette::DANGER
            },
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: palette::ERROR_TEXT,
            border: Border {
                radius: glass::RADIUS_CONTROL.into(),
                width: 1.0,
                color: Color {
                    a: 0.38,
                    ..palette::DANGER
                },
            },
            ..base
        }
    }
}

pub fn input_style() -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    input_with_radius(10.0)
}

pub fn spotlight_input_style() -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    input_with_radius(12.0)
}

/// Inputs stay a well, but the glass behind still shows through it.
const INPUT_RECESS_ALPHA: f32 = 0.46;

fn input_with_radius(radius: f32) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |theme, status| {
        if is_high_contrast(theme) {
            let (width, color) = match status {
                text_input::Status::Focused { .. } => (3.0, hc::HIGHLIGHT),
                text_input::Status::Hovered => (2.0, hc::HOTLIGHT),
                text_input::Status::Active => (2.0, hc::TEXT),
                text_input::Status::Disabled => (2.0, hc::DISABLED),
            };
            return text_input::Style {
                background: Background::Color(hc::FACE),
                border: Border {
                    radius: radius.into(),
                    width,
                    color,
                },
                icon: hc::TEXT,
                // Dimmer than typed text yet far above 4.5:1 on black.
                placeholder: Color {
                    a: 0.75,
                    ..hc::TEXT
                },
                value: hc::TEXT,
                selection: Color {
                    a: 0.6,
                    ..hc::HIGHLIGHT
                },
            };
        }
        let border_color = match status {
            text_input::Status::Focused { .. } => palette::WARNING,
            text_input::Status::Hovered => palette::ACCENT,
            text_input::Status::Active | text_input::Status::Disabled => palette::BORDER_ESSENTIAL,
        };
        let border_width = if matches!(status, text_input::Status::Focused { .. }) {
            2.0
        } else {
            1.0
        };
        text_input::Style {
            background: Background::Color(glass_recess(INPUT_RECESS_ALPHA)),
            border: Border {
                radius: radius.into(),
                width: border_width,
                color: border_color,
            },
            icon: palette::TEXT_SECONDARY,
            placeholder: palette::PLACEHOLDER,
            value: palette::TEXT_PRIMARY,
            selection: Color {
                a: 0.35,
                ..palette::ACCENT
            },
        }
    }
}

pub fn card_style(border_color: Color, border_width: f32) -> impl Fn(&Theme) -> container::Style {
    let resolved_border = if border_color == palette::MUTED {
        palette::BORDER_SUBTLE
    } else if border_color == palette::DANGER {
        palette::ERROR_TEXT
    } else {
        border_color
    };
    glass_card_container(glass::RADIUS_CARD, border_width, resolved_border)
}

pub fn subtle_rule_style() -> impl Fn(&Theme) -> rule::Style {
    move |theme| rule::Style {
        color: if is_high_contrast(theme) {
            hc::TEXT
        } else {
            palette::BORDER_SUBTLE
        },
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

pub fn apple_slider_style() -> impl Fn(&Theme, slider::Status) -> slider::Style {
    move |theme, status| {
        if is_high_contrast(theme) {
            return slider::Style {
                rail: slider::Rail {
                    backgrounds: (
                        Background::Color(hc::HIGHLIGHT),
                        Background::Color(hc::TEXT),
                    ),
                    width: 4.0,
                    border: Border {
                        radius: 999.0.into(),
                        ..Default::default()
                    },
                },
                handle: slider::Handle {
                    shape: slider::HandleShape::Circle { radius: 8.0 },
                    background: Background::Color(match status {
                        slider::Status::Active => hc::TEXT,
                        slider::Status::Hovered | slider::Status::Dragged => hc::HOTLIGHT,
                    }),
                    border_width: 2.0,
                    border_color: hc::FACE,
                },
            };
        }
        let handle_color = match status {
            slider::Status::Dragged => palette::ACCENT_HOVER,
            slider::Status::Hovered => Color::WHITE,
            slider::Status::Active => palette::TEXT_PRIMARY,
        };
        slider::Style {
            rail: slider::Rail {
                backgrounds: (
                    Background::Color(palette::ACCENT),
                    Background::Color(palette::BORDER_ESSENTIAL),
                ),
                width: 4.0,
                border: Border {
                    radius: 999.0.into(),
                    ..Default::default()
                },
            },
            handle: slider::Handle {
                shape: slider::HandleShape::Circle { radius: 7.5 },
                background: Background::Color(handle_color),
                border_width: 1.5,
                border_color: palette::CANVAS,
            },
        }
    }
}

pub fn apple_toggler_style() -> impl Fn(&Theme, toggler::Status) -> toggler::Style {
    move |theme, status| {
        let (is_toggled, hovered, disabled) = match status {
            toggler::Status::Active { is_toggled } => (is_toggled, false, false),
            toggler::Status::Hovered { is_toggled } => (is_toggled, true, false),
            toggler::Status::Disabled { is_toggled } => (is_toggled, false, true),
        };
        if is_high_contrast(theme) {
            let (track, knob, outline) = if disabled {
                (hc::FACE, hc::DISABLED, hc::DISABLED)
            } else if is_toggled {
                (hc::HIGHLIGHT, hc::HIGHLIGHT_TEXT, hc::TEXT)
            } else {
                (
                    hc::FACE,
                    hc::TEXT,
                    if hovered { hc::HOTLIGHT } else { hc::TEXT },
                )
            };
            return toggler::Style {
                background: Background::Color(track),
                background_border_width: 2.0,
                background_border_color: outline,
                foreground: Background::Color(knob),
                foreground_border_width: 0.0,
                foreground_border_color: Color::TRANSPARENT,
                text_color: Some(hc::TEXT),
                border_radius: None,
                padding_ratio: 0.12,
            };
        }
        let bg = if disabled {
            glass_recess(0.34)
        } else if is_toggled {
            if hovered {
                palette::ACCENT_HOVER
            } else {
                palette::ACCENT
            }
        } else if hovered {
            glass_fill(glass::CONTROL_FILL_PRESSED)
        } else {
            glass_recess(0.52)
        };
        toggler::Style {
            background: Background::Color(bg),
            background_border_width: 1.0,
            background_border_color: palette::BORDER_ESSENTIAL,
            foreground: Background::Color(if is_toggled && !disabled {
                palette::CANVAS
            } else {
                palette::TEXT_PRIMARY
            }),
            foreground_border_width: 0.0,
            foreground_border_color: Color::TRANSPARENT,
            text_color: Some(palette::TEXT_PRIMARY),
            border_radius: None,
            padding_ratio: 0.12,
        }
    }
}

pub fn apple_progress_style() -> impl Fn(&Theme) -> progress_bar::Style {
    move |theme| {
        if is_high_contrast(theme) {
            return progress_bar::Style {
                background: Background::Color(hc::FACE),
                bar: Background::Color(hc::HIGHLIGHT),
                border: Border {
                    radius: 999.0.into(),
                    width: 2.0,
                    color: hc::TEXT,
                },
            };
        }
        progress_bar_glass()
    }
}

fn progress_bar_glass() -> progress_bar::Style {
    progress_bar::Style {
        background: Background::Color(glass_recess(0.46)),
        bar: Background::Color(palette::ACCENT),
        border: Border {
            radius: 999.0.into(),
            width: 1.0,
            color: palette::BORDER_SUBTLE,
        },
    }
}

pub fn slim_scrollable_style() -> impl Fn(&Theme, scrollable::Status) -> scrollable::Style {
    move |_theme, status| {
        let hovered_v = matches!(
            status,
            scrollable::Status::Hovered {
                is_vertical_scrollbar_hovered: true,
                ..
            } | scrollable::Status::Dragged {
                is_vertical_scrollbar_dragged: true,
                ..
            }
        );
        let hovered_h = matches!(
            status,
            scrollable::Status::Hovered {
                is_horizontal_scrollbar_hovered: true,
                ..
            } | scrollable::Status::Dragged {
                is_horizontal_scrollbar_dragged: true,
                ..
            }
        );
        let make_rail = |hovered: bool| scrollable::Rail {
            background: Some(Background::Color(Color::TRANSPARENT)),
            border: Border::default(),
            scroller: scrollable::Scroller {
                background: Background::Color(if hovered {
                    palette::BORDER_ESSENTIAL
                } else {
                    Color {
                        a: 0.45,
                        ..palette::BORDER_ESSENTIAL
                    }
                }),
                border: Border {
                    radius: 999.0.into(),
                    ..Default::default()
                },
            },
        };
        scrollable::Style {
            container: container::Style::default(),
            vertical_rail: make_rail(hovered_v),
            horizontal_rail: make_rail(hovered_h),
            gap: None,
            auto_scroll: scrollable::AutoScroll {
                background: Background::Color(palette::SCRIM_HUD),
                border: Border {
                    radius: 999.0.into(),
                    width: 1.0,
                    color: palette::BORDER_SPECULAR,
                },
                shadow: Shadow::default(),
                icon: palette::TEXT_PRIMARY,
            },
        }
    }
}

pub fn tooltip_style() -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        if is_high_contrast(theme) {
            return container::Style {
                text_color: Some(hc::TEXT),
                ..hc_container(hc::TEXT, 2.0, 8.0)
            };
        }
        glass_tooltip()
    }
}

fn glass_tooltip() -> container::Style {
    container::Style {
        text_color: Some(palette::TEXT_PRIMARY),
        // Small and numerous, so quad-glass: a graphite top-lit sheen that stays dark enough for
        // primary text over any tile (at least 11:1 even over pure white).
        background: Some(vertical_sheen(
            Color::from_rgba(0.15, 0.15, 0.16, 0.95),
            Color::from_rgba(0.12, 0.12, 0.13, 0.96),
        )),
        border: Border {
            radius: 8.0.into(),
            width: 1.0,
            color: glass_stroke(0.24),
        },
        shadow: Shadow {
            color: Color {
                a: 0.40,
                ..Color::BLACK
            },
            offset: Vector::new(0.0, 6.0),
            blur_radius: 16.0,
        },
        ..Default::default()
    }
}

pub fn status_tint_style(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        if is_high_contrast(theme) {
            return hc_container(hc_border(color), 2.0, 10.0);
        }
        container::Style {
            background: Some(Background::Color(Color { a: 0.14, ..color })),
            border: Border {
                radius: 10.0.into(),
                width: 1.0,
                color: Color { a: 0.45, ..color },
            },
            ..Default::default()
        }
    }
}

pub fn badge_chip_style(border_color: Color) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        if is_high_contrast(theme) {
            // An "off" chip (muted border) keeps a thin white outline; a lit one a heavy one.
            let off = border_color == palette::MUTED;
            return hc_container(hc_border(border_color), if off { 1.0 } else { 2.0 }, 999.0);
        }
        container::Style {
            background: Some(Background::Color(palette::SCRIM_HUD)),
            border: Border {
                radius: 999.0.into(),
                width: 1.0,
                color: border_color,
            },
            ..Default::default()
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn relative_luminance(color: Color) -> f32 {
        fn linear(channel: f32) -> f32 {
            if channel <= 0.03928 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    pub(crate) fn contrast_ratio(a: Color, b: Color) -> f32 {
        let l1 = relative_luminance(a);
        let l2 = relative_luminance(b);
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    fn composite_over(fg: Color, bg: Color) -> Color {
        let a = fg.a;
        Color {
            r: fg.r * a + bg.r * (1.0 - a),
            g: fg.g * a + bg.g * (1.0 - a),
            b: fg.b * a + bg.b * (1.0 - a),
            a: 1.0,
        }
    }

    fn inputs() -> GlassInputs {
        GlassInputs {
            vibrancy_applied: true,
            ..GlassInputs::default()
        }
    }

    #[test]
    fn appearance_matrix_resolves_each_condition() {
        // Acrylic or Mica with a translucent surface: glass over DWM.
        let glass = GlassAppearance::resolve(inputs());
        assert_eq!(glass.mode, GlassMode::Glass);
        assert!(glass.dwm_active);
        assert!(!glass.reduce_motion);

        // Neither a rejected backdrop nor an opaque swapchain can produce desktop glass.
        for broken in [
            GlassInputs {
                vibrancy_applied: false,
                ..inputs()
            },
            GlassInputs {
                surface_opaque: true,
                ..inputs()
            },
        ] {
            let appearance = GlassAppearance::resolve(broken);
            assert_eq!(appearance.mode, GlassMode::Frosted);
            assert!(!appearance.dwm_active, "an opaque surface is not vibrancy");
            assert_eq!(appearance.ambient_alpha(), 1.0);
            assert_eq!(appearance.app_background_color(), palette::CANVAS);
        }

        // BackdropMode::Solid, OS transparency off and the kill switch all frost the panels.
        for frosted in [
            GlassInputs {
                backdrop_mode: BackdropMode::Solid,
                ..inputs()
            },
            GlassInputs {
                system_transparency: false,
                ..inputs()
            },
            GlassInputs {
                force_frosted: true,
                ..inputs()
            },
        ] {
            let appearance = GlassAppearance::resolve(frosted);
            assert_eq!(appearance.mode, GlassMode::Frosted);
            assert!(!appearance.dwm_active);
            assert!(
                !appearance.shader_chrome(),
                "the cheap fallback must not run the living light"
            );
            assert_eq!(appearance.ambient_alpha(), 1.0);
        }

        // High contrast wins over everything and stops all motion.
        let solid = GlassAppearance::resolve(GlassInputs {
            system_high_contrast: true,
            ..inputs()
        });
        assert_eq!(solid.mode, GlassMode::Solid);
        assert!(solid.is_solid() && solid.high_contrast);
        assert!(solid.reduce_motion);
    }

    #[test]
    fn reduced_motion_stops_the_living_light_but_keeps_the_look() {
        let calm = GlassAppearance::resolve(GlassInputs {
            reduce_motion: true,
            ..inputs()
        });
        assert_eq!(calm.mode, GlassMode::Glass);
        assert!(calm.reduce_motion);
        assert!(calm.dwm_active);
    }

    #[test]
    fn translucent_window_only_when_dwm_and_surface_agree() {
        assert_eq!(
            GlassAppearance::resolve(inputs()).app_background_color(),
            Color::TRANSPARENT
        );
        assert!(GlassAppearance::resolve(inputs()).ambient_alpha() < 1.0);
        // Leave a visible contribution from the actual system backdrop.
        const {
            assert!(glass::AMBIENT_ALPHA_DWM <= 0.60);
        }
    }

    #[test]
    fn glass_tokens_are_consistent() {
        assert_eq!(glass::concentric_radius(24.0, 14.0), 10.0);
        assert_eq!(glass::concentric_radius(24.0, 40.0), 6.0, "never below 6");
        const {
            assert!(glass::RADIUS_CONTROL > glass::RADIUS_SHEET);
        }
        const {
            assert!(glass::RADIUS_SHEET > glass::RADIUS_PANEL);
        }
        const {
            assert!(glass::RADIUS_PANEL > glass::RADIUS_CARD);
        }
    }

    #[test]
    fn controls_inside_glass_stay_translucent() {
        let theme = wallora_theme();
        for status in [
            button::Status::Active,
            button::Status::Hovered,
            button::Status::Pressed,
        ] {
            let Some(Background::Color(fill)) = pill_button_style(false)(&theme, status).background
            else {
                panic!("pill buttons paint a colour fill")
            };
            assert!(fill.a < 0.5, "{status:?} fill must let the glass show");
        }
        let Some(Background::Gradient(iced::Gradient::Linear(card))) =
            bento_card_style()(&theme).background
        else {
            panic!("cards paint a gradient")
        };
        for stop in card.stops.iter().flatten() {
            assert!(stop.color.a < 0.5, "cards are translucent");
        }
    }

    #[test]
    fn card_text_keeps_aa_over_the_brightest_ambient() {
        let theme = wallora_theme();
        let canvas = Color {
            a: glass::AMBIENT_ALPHA_DWM,
            ..palette::CANVAS
        };
        let large = Color {
            a: glass::NATIVE_PANEL_ALPHA,
            ..palette::SIDEBAR
        };
        let small = Color {
            a: glass::NATIVE_PANEL_ALPHA,
            ..palette::SURFACE
        };
        let backdrop = Color::WHITE;
        let underneath = composite_over(canvas, backdrop);
        let bright = [
            composite_over(large, underneath),
            composite_over(small, underneath),
            palette::SURFACE_RAISED,
        ];
        for card in [
            bento_card_style()(&theme),
            card_style(palette::WARNING, 1.0)(&theme),
        ] {
            for fill in all_stops(card.background) {
                for under in bright {
                    let surface = composite_over(fill, under);
                    assert!(
                        contrast_ratio(palette::TEXT_SECONDARY, surface) >= 4.9,
                        "secondary text on a card over {under:?}"
                    );
                    assert!(contrast_ratio(palette::TEXT_PRIMARY, surface) >= 8.0);
                }
            }
        }
    }

    fn first_stop(background: Option<Background>) -> Color {
        match background {
            Some(Background::Color(c)) => c,
            Some(Background::Gradient(iced::Gradient::Linear(g))) => {
                g.stops.iter().flatten().next().expect("a stop").color
            }
            _ => panic!("expected a fill"),
        }
    }

    fn all_stops(background: Option<Background>) -> Vec<Color> {
        match background {
            Some(Background::Color(c)) => vec![c],
            Some(Background::Gradient(iced::Gradient::Linear(g))) => {
                g.stops.iter().flatten().map(|s| s.color).collect()
            }
            _ => panic!("expected a fill"),
        }
    }

    #[test]
    fn graphite_controls_borrow_color_instead_of_competing_with_wallpapers() {
        let theme = wallora_theme();
        let selected =
            first_stop(pill_button_style(true)(&theme, button::Status::Active).background);
        let idle = first_stop(pill_button_style(false)(&theme, button::Status::Active).background);
        assert!(selected.a > idle.a, "selection has a stronger surface");
        for tone in [
            selected,
            idle,
            glass_card_fill(CARD_FILL_TOP),
            palette::SURFACE,
        ] {
            let chroma = tone.r.max(tone.g).max(tone.b) - tone.r.min(tone.g).min(tone.b);
            assert!(
                chroma < 0.04,
                "neutral material, not a second accent: {tone:?}"
            );
        }
        for surface in [palette::CANVAS, palette::SURFACE_RAISED] {
            assert!(
                contrast_ratio(palette::TEXT_PRIMARY, composite_over(selected, surface)) >= 7.0
            );
            assert!(contrast_ratio(palette::TEXT_SECONDARY, composite_over(idle, surface)) >= 4.5);
        }
    }

    #[test]
    fn commit_action_has_distinct_feedback_without_a_colored_shadow() {
        let theme = wallora_theme();
        for (status, expected_ink) in [
            (button::Status::Active, palette::PRIMARY_FILL),
            (button::Status::Hovered, palette::PRIMARY_HOVER),
            (button::Status::Pressed, palette::PRIMARY_PRESSED),
        ] {
            let style = primary_button_style()(&theme, status);
            assert_eq!(first_stop(style.background), expected_ink);
            let shadow = style.shadow.color;
            assert_eq!(shadow.r, shadow.g);
            assert_eq!(shadow.g, shadow.b);
        }
    }

    #[test]
    fn wells_stay_translucent_so_the_glass_shows_through() {
        let theme = wallora_theme();
        let Background::Color(input) = input_style()(&theme, text_input::Status::Active).background
        else {
            panic!("inputs paint a colour")
        };
        assert!(
            input.a < 0.6,
            "inputs are wells over glass, not opaque slabs"
        );
        // The well is still dark enough for light text on any glass body.
        let over_glass = composite_over(input, Color::from_rgb(0.30, 0.32, 0.45));
        assert!(contrast_ratio(palette::TEXT_PRIMARY, over_glass) >= 7.0);
        assert!(contrast_ratio(palette::TEXT_SECONDARY, over_glass) >= 4.5);

        let Background::Color(track) = progress_track()(&theme) else {
            panic!("progress track paints a colour")
        };
        assert!(track.a < 0.6);
        for toggled in [false, true] {
            for status in [
                toggler::Status::Active {
                    is_toggled: toggled,
                },
                toggler::Status::Hovered {
                    is_toggled: toggled,
                },
            ] {
                let style = apple_toggler_style()(&theme, status);
                // The switch outline stays a non-text 3:1 contrast against the dark well.
                assert!(
                    contrast_ratio(style.background_border_color, palette::CANVAS) >= 3.0,
                    "{status:?}"
                );
            }
        }
        // The sheet card itself paints nothing; the shell wraps it in one glass panel.
        assert!(floating_sheet_style()(&theme).background.is_none());
    }

    fn progress_track() -> impl Fn(&Theme) -> Background {
        move |theme| apple_progress_style()(theme).background
    }

    #[test]
    fn enabled_primary_cta_is_opaque_and_legible_even_over_white() {
        let theme = wallora_theme();
        for status in [
            button::Status::Active,
            button::Status::Hovered,
            button::Status::Pressed,
        ] {
            let style = primary_button_style()(&theme, status);
            for stop in all_stops(style.background) {
                assert_eq!(stop.a, 1.0, "{status:?} shields its ink from the wallpaper");
                // The CTA sits on dark glass: preserve contrast on the composited blue.
                for under in [
                    palette::CANVAS,
                    palette::SURFACE,
                    Color::BLACK,
                    Color::WHITE,
                ] {
                    let blended = composite_over(stop, under);
                    assert!(
                        contrast_ratio(style.text_color, blended) >= 4.5,
                        "{status:?} ink on {under:?}"
                    );
                }
            }
        }
        // The resting button keeps its brand hue at the top edge.
        let rest = first_stop(primary_button_style()(&theme, button::Status::Active).background);
        assert_eq!(rest, palette::PRIMARY_FILL);
        // Disabled falls back to a quiet translucent fill with readable secondary text.
        let off = primary_button_style()(&theme, button::Status::Disabled);
        let fill = first_stop(off.background);
        assert!(fill.a < 0.5);
        assert!(
            contrast_ratio(off.text_color, composite_over(fill, palette::CANVAS)) >= 4.5,
            "disabled label"
        );
    }

    #[test]
    fn renew_audit_hovered_input_and_enabled_switch_keep_control_contrast() {
        let theme = wallora_theme();
        let field = input_style()(&theme, text_input::Status::Hovered);
        assert!(
            contrast_ratio(
                composite_over(field.border.color, palette::TRACK_RECESSED),
                palette::TRACK_RECESSED,
            ) >= 3.0
        );

        let switch = apple_toggler_style()(&theme, toggler::Status::Active { is_toggled: true });
        let Background::Color(track) = switch.background else {
            panic!("expected solid track")
        };
        let Background::Color(handle) = switch.foreground else {
            panic!("expected solid handle")
        };
        assert!(contrast_ratio(track, handle) >= 3.0);
    }

    #[test]
    fn palette_meets_wcag_aa_contrast_targets() {
        for bg in [
            palette::CANVAS,
            palette::SIDEBAR,
            palette::SURFACE,
            palette::SURFACE_RAISED,
            palette::SURFACE_SHEET,
        ] {
            assert!(contrast_ratio(palette::TEXT_PRIMARY, bg) >= 7.0);
            assert!(contrast_ratio(palette::TEXT_SECONDARY, bg) >= 4.5);
            assert!(contrast_ratio(palette::WARNING, bg) >= 4.5);
            assert!(contrast_ratio(palette::SUCCESS, bg) >= 4.5);
            assert!(contrast_ratio(palette::ERROR_TEXT, bg) >= 4.5);
        }

        // Primary CTA dark ink on accent must exceed 4.5:1.
        assert!(contrast_ratio(palette::CANVAS, palette::ACCENT) >= 4.5);

        // HUD scrim composited over worst-case bright white wallpaper must still maintain >= 7.0:1!
        let worst_case_scrim = composite_over(palette::SCRIM_HUD, Color::WHITE);
        assert!(contrast_ratio(palette::TEXT_PRIMARY, worst_case_scrim) >= 7.0);
        assert!(contrast_ratio(palette::TEXT_SECONDARY, worst_case_scrim) >= 4.5);

        // Non-text essential borders, tile selection, and focus rings must stay >= 3.0:1.
        assert!(contrast_ratio(palette::BORDER_ESSENTIAL, palette::SURFACE) >= 3.0);
        assert!(contrast_ratio(palette::BORDER_ESSENTIAL, palette::CANVAS) >= 3.0);
        assert!(contrast_ratio(palette::TEXT_PRIMARY, palette::SURFACE) >= 3.0);
        assert!(contrast_ratio(palette::WARNING, palette::CANVAS) >= 3.0);
    }

    #[test]
    fn placeholder_ink_is_readable_yet_clearly_not_a_value() {
        let theme = wallora_theme();
        let Background::Color(well) = input_style()(&theme, text_input::Status::Active).background
        else {
            panic!("inputs paint a colour")
        };
        let style = input_style()(&theme, text_input::Status::Active);
        assert_eq!(style.placeholder, palette::PLACEHOLDER);
        // Over the brightest glass body the well can sit on.
        for body in [
            Color::from_rgb(0.30, 0.32, 0.45),
            composite_over(palette::SURFACE_RAISED, Color::BLACK),
        ] {
            let surface = composite_over(well, body);
            assert!(
                contrast_ratio(palette::PLACEHOLDER, surface) >= 4.5,
                "placeholder over {body:?}"
            );
            // Dimmer than typed text and than the labels beside the field.
            assert!(
                contrast_ratio(palette::PLACEHOLDER, surface)
                    < contrast_ratio(palette::TEXT_SECONDARY, surface) - 0.5
            );
            assert!(
                contrast_ratio(palette::PLACEHOLDER, surface)
                    < contrast_ratio(palette::TEXT_PRIMARY, surface) - 2.0
            );
        }
    }

    #[test]
    fn high_contrast_theme_is_detected_and_the_glass_theme_is_not() {
        assert!(is_high_contrast(&wallora_high_contrast_theme()));
        assert!(!is_high_contrast(&wallora_theme()));
    }

    fn solid_fill(background: Option<Background>) -> Color {
        match background {
            Some(Background::Color(c)) => c,
            other => panic!("high contrast paints a flat colour, got {other:?}"),
        }
    }

    #[test]
    fn high_contrast_cards_and_wells_are_opaque_with_hard_borders() {
        let theme = wallora_high_contrast_theme();
        let glass_theme = wallora_theme();
        for style in [
            bento_card_style()(&theme),
            card_style(palette::WARNING, 1.0)(&theme),
            recessed_style(8.0)(&theme),
            segmented_track_style()(&theme),
            tooltip_style()(&theme),
            status_tint_style(palette::WARNING)(&theme),
            badge_chip_style(palette::SUCCESS)(&theme),
        ] {
            let fill = solid_fill(style.background);
            assert_eq!(fill, hc::FACE);
            assert!(fill.a >= 1.0, "no translucency under high contrast");
            assert!(style.border.width >= 1.0);
            assert!(contrast_ratio(style.border.color, hc::FACE) >= 7.0);
            assert_eq!(style.shadow, Shadow::default());
        }
        // A semantic card border survives; a hairline turns white.
        assert_eq!(
            card_style(palette::WARNING, 1.0)(&theme).border.color,
            palette::WARNING
        );
        assert_eq!(bento_card_style()(&theme).border.color, hc::TEXT);
        // The glass theme is untouched.
        assert!(bento_card_style()(&glass_theme).shadow != Shadow::default());
        // An unlit chip keeps a thinner outline than a lit one.
        assert!(
            badge_chip_style(palette::MUTED)(&theme).border.width
                < badge_chip_style(palette::SUCCESS)(&theme).border.width
        );
    }

    #[test]
    fn high_contrast_control_states_use_system_semantics() {
        let theme = wallora_high_contrast_theme();
        for style_fn in [pill_button_style(false), pill_button_style(true)] {
            for status in [
                button::Status::Active,
                button::Status::Hovered,
                button::Status::Pressed,
                button::Status::Disabled,
            ] {
                let style = style_fn(&theme, status);
                let fill = solid_fill(style.background);
                assert!(fill.a >= 1.0, "{status:?} fill is opaque");
                assert!(
                    contrast_ratio(style.text_color, fill) >= 7.0,
                    "{status:?} label {:?} on {fill:?}",
                    style.text_color
                );
                assert!(style.border.width >= 2.0);
            }
        }
        // Idle is face-on-white-ink; hot and selected invert to the highlight colour.
        let idle = pill_button_style(false)(&theme, button::Status::Active);
        assert_eq!(solid_fill(idle.background), hc::FACE);
        assert_eq!(idle.text_color, hc::TEXT);
        let hot = pill_button_style(false)(&theme, button::Status::Hovered);
        assert_eq!(solid_fill(hot.background), hc::HIGHLIGHT);
        assert_eq!(hot.text_color, hc::HIGHLIGHT_TEXT);
        let selected = pill_button_style(true)(&theme, button::Status::Active);
        assert_eq!(solid_fill(selected.background), hc::HIGHLIGHT);
        // Selected is not only a colour change: its outline is heavier than a hot item's.
        assert!(selected.border.width > hot.border.width);
        // Disabled uses the system disabled-text colour, not a dim tint.
        let off = pill_button_style(false)(&theme, button::Status::Disabled);
        assert_eq!(off.text_color, hc::DISABLED);
        // Quiet icon, sidebar and segmented controls drop to nothing when idle, but not when lit.
        type StyleFn = Box<dyn Fn(&Theme, button::Status) -> button::Style>;
        let quiet_styles: [StyleFn; 3] = [
            Box::new(ghost_icon_button_style(false)),
            Box::new(sidebar_item_style(false)),
            Box::new(segmented_item_style(false)),
        ];
        for quiet in quiet_styles {
            assert_eq!(
                solid_fill(quiet(&theme, button::Status::Active).background),
                Color::TRANSPARENT
            );
            assert_eq!(
                solid_fill(quiet(&theme, button::Status::Hovered).background),
                hc::HIGHLIGHT
            );
        }
        // The committing action keeps its own hue.
        let primary = primary_button_style()(&theme, button::Status::Active);
        assert_eq!(solid_fill(primary.background), hc::HOTLIGHT);
        assert!(contrast_ratio(primary.text_color, hc::HOTLIGHT) >= 7.0);
    }

    #[test]
    fn high_contrast_inputs_toggles_and_tracks_are_flat_and_visible() {
        let theme = wallora_high_contrast_theme();
        let focused = input_style()(&theme, text_input::Status::Focused { is_hovered: false });
        let idle = input_style()(&theme, text_input::Status::Active);
        assert_eq!(solid_fill(Some(idle.background)), hc::FACE);
        assert!(
            focused.border.width > idle.border.width,
            "focus is not colour only"
        );
        assert_eq!(focused.border.color, hc::HIGHLIGHT);
        assert!(contrast_ratio(idle.border.color, hc::FACE) >= 7.0);
        // Placeholder stays readable on black but is dimmer than typed text.
        let placeholder = composite_over(idle.placeholder, hc::FACE);
        assert!(contrast_ratio(placeholder, hc::FACE) >= 7.0);
        assert!(placeholder.r < idle.value.r);

        let on = apple_toggler_style()(&theme, toggler::Status::Active { is_toggled: true });
        let off = apple_toggler_style()(&theme, toggler::Status::Active { is_toggled: false });
        assert_eq!(solid_fill(Some(on.background)), hc::HIGHLIGHT);
        assert_eq!(solid_fill(Some(off.background)), hc::FACE);
        assert!(
            contrast_ratio(
                solid_fill(Some(on.background)),
                solid_fill(Some(on.foreground))
            ) >= 7.0
        );
        assert!(on.background_border_width >= 2.0 && off.background_border_width >= 2.0);

        let bar = apple_progress_style()(&theme);
        assert_eq!(solid_fill(Some(bar.background)), hc::FACE);
        assert_eq!(solid_fill(Some(bar.bar)), hc::HIGHLIGHT);
        assert_eq!(subtle_rule_style()(&theme).color, hc::TEXT);
    }
    #[test]
    fn every_interface_font_is_polaris_and_small_text_is_semibold() {
        for font in [FONT_REGULAR, FONT_MEDIUM, FONT_SEMIBOLD] {
            assert_eq!(font.family, Family::Name("Salted Flutters Polaris"));
        }
        assert_eq!(font_for_size(9, FONT_REGULAR), FONT_SEMIBOLD);
        assert_eq!(font_for_size(12, FONT_MEDIUM), FONT_SEMIBOLD);
        assert_eq!(font_for_size(13, FONT_MEDIUM), FONT_MEDIUM);
        assert_eq!(font_for_size(14, FONT_REGULAR), FONT_REGULAR);

        // Source rule: no system or monospace family, and every literal text size of 12 px or
        // less sits in a chain whose font is Semibold.
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        fn close(src: &str, open: usize) -> usize {
            let (mut depth, mut in_str) = (0_i32, false);
            let bytes = src.as_bytes();
            let mut i = open;
            while i < bytes.len() {
                match bytes[i] {
                    b'\\' if in_str => i += 1,
                    b'"' => in_str = !in_str,
                    b'(' | b'[' | b'{' if !in_str => depth += 1,
                    b')' | b']' | b'}' if !in_str => {
                        depth -= 1;
                        if depth == 0 {
                            return i + 1;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            src.len()
        }
        let mut files = Vec::new();
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let mut violations = Vec::new();
        let mut small = 0;
        for path in files {
            let source = std::fs::read_to_string(&path).unwrap();
            let body = source
                .split("#[cfg(test)]\nmod tests")
                .next()
                .unwrap_or(&source);
            if !path.ends_with("theme.rs") {
                assert!(!body.contains("Family::Monospace"), "{}", path.display());
            }
            for start in ["text(", "text_input(", "span("] {
                for (at, _) in body.match_indices(start) {
                    let prev = body[..at].chars().next_back().unwrap_or(' ');
                    if prev.is_alphanumeric() || prev == '_' || prev == ':' {
                        continue;
                    }
                    let mut end = close(body, at + start.len() - 1);
                    let (mut size, mut font) = (None, None);
                    loop {
                        let rest = &body[end..];
                        let trimmed = rest.trim_start();
                        let Some(call) = trimmed.strip_prefix('.') else {
                            break;
                        };
                        let name_len = call
                            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                            .unwrap_or(0);
                        if name_len == 0 || !call[name_len..].starts_with('(') {
                            break;
                        }
                        let open = end + (rest.len() - trimmed.len()) + 1 + name_len;
                        let stop = close(body, open);
                        let arg = body[open + 1..stop - 1].trim();
                        match &call[..name_len] {
                            "size" => size = arg.parse::<f32>().ok().or(size),
                            "font" => font = Some(arg.to_string()),
                            _ => {}
                        }
                        end = stop;
                    }
                    if size.is_some_and(|px| px <= SMALL_TEXT_MAX_PX as f32) {
                        small += 1;
                    }
                    if size.is_some_and(|px| px <= SMALL_TEXT_MAX_PX as f32)
                        && font.as_deref() != Some("FONT_SEMIBOLD")
                    {
                        let line = body[..at].matches('\n').count() + 1;
                        violations.push(format!("{}:{line}", path.display()));
                    }
                }
            }
        }
        assert!(
            small > 100,
            "the scan must really see the small text: {small}"
        );
        assert!(
            violations.is_empty(),
            "small text not Semibold: {violations:?}"
        );
    }
}
