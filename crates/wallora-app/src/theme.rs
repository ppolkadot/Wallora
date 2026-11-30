use iced::font::{Family, Weight};
use iced::gradient::Linear;
use iced::theme::Palette;
use iced::widget::{
    button, container, progress_bar, rule, scrollable, slider, text_input, toggler,
};
use iced::{Background, Border, Color, Font, Radians, Shadow, Theme, Vector};

pub const FONT_REGULAR: Font = Font {
    family: Family::Name("Segoe UI"),
    weight: Weight::Normal,
    stretch: iced::font::Stretch::Normal,
    style: iced::font::Style::Normal,
};

pub const FONT_MEDIUM: Font = Font {
    family: Family::Name("Segoe UI"),
    weight: Weight::Medium,
    stretch: iced::font::Stretch::Normal,
    style: iced::font::Style::Normal,
};

pub const FONT_SEMIBOLD: Font = Font {
    family: Family::Name("Segoe UI"),
    weight: Weight::Semibold,
    stretch: iced::font::Stretch::Normal,
    style: iced::font::Style::Normal,
};

pub const FONT_MONO: Font = Font {
    family: Family::Monospace,
    weight: Weight::Normal,
    stretch: iced::font::Stretch::Normal,
    style: iced::font::Style::Normal,
};

/// Apple OS "Tahoe Liquid Glass" design tokens for Wallora.
pub mod palette {
    use iced::Color;

    pub const CANVAS: Color = Color::from_rgb(
        0x11 as f32 / 255.0,
        0x11 as f32 / 255.0,
        0x16 as f32 / 255.0,
    );
    pub const SIDEBAR: Color = Color::from_rgb(
        0x17 as f32 / 255.0,
        0x17 as f32 / 255.0,
        0x1F as f32 / 255.0,
    );
    pub const SURFACE: Color = Color::from_rgb(
        0x1E as f32 / 255.0,
        0x1E as f32 / 255.0,
        0x28 as f32 / 255.0,
    );
    pub const SURFACE_RAISED: Color = Color::from_rgb(
        0x28 as f32 / 255.0,
        0x28 as f32 / 255.0,
        0x35 as f32 / 255.0,
    );
    pub const SURFACE_SHEET: Color = Color::from_rgb(
        0x24 as f32 / 255.0,
        0x24 as f32 / 255.0,
        0x30 as f32 / 255.0,
    );
    pub const TRACK_RECESSED: Color = Color::from_rgb(
        0x14 as f32 / 255.0,
        0x14 as f32 / 255.0,
        0x1B as f32 / 255.0,
    );
    pub const SCRIM_HUD: Color = Color {
        r: 10.0 / 255.0,
        g: 10.0 / 255.0,
        b: 14.0 / 255.0,
        a: 0.88,
    };
    pub const MUTED: Color = Color::from_rgb(
        0x56 as f32 / 255.0,
        0x56 as f32 / 255.0,
        0x66 as f32 / 255.0,
    );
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
    pub const BORDER_ESSENTIAL: Color = Color::from_rgb(
        0x8C as f32 / 255.0,
        0x8C as f32 / 255.0,
        0x9E as f32 / 255.0,
    );
    pub const TEXT_SECONDARY: Color = Color::from_rgb(
        0xB2 as f32 / 255.0,
        0xB2 as f32 / 255.0,
        0xBE as f32 / 255.0,
    );
    pub const TEXT_PRIMARY: Color = Color::from_rgb(
        0xF5 as f32 / 255.0,
        0xF5 as f32 / 255.0,
        0xF7 as f32 / 255.0,
    );
    pub const ACCENT: Color = Color::from_rgb(
        0xFF as f32 / 255.0,
        0x7A as f32 / 255.0,
        0x1A as f32 / 255.0,
    );
    pub const ACCENT_HOVER: Color = Color::from_rgb(
        0xFF as f32 / 255.0,
        0x8F as f32 / 255.0,
        0x3C as f32 / 255.0,
    );
    pub const ACCENT_PRESSED: Color = Color::from_rgb(
        0xE0 as f32 / 255.0,
        0x64 as f32 / 255.0,
        0x0C as f32 / 255.0,
    );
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
}

/// Controls whether glass chrome shells paint translucent over Windows DWM Acrylic/Mica
/// or opaque high-contrast obsidian.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SurfaceAppearance {
    pub translucent: bool,
}

impl SurfaceAppearance {
    pub const fn app_background_color(self) -> Color {
        if self.translucent {
            Color::TRANSPARENT
        } else {
            palette::CANVAS
        }
    }

    pub const fn canvas_fill(self) -> Color {
        if self.translucent {
            Color {
                a: 0.85,
                ..palette::CANVAS
            }
        } else {
            palette::CANVAS
        }
    }

    pub const fn sidebar_fill(self) -> Color {
        if self.translucent {
            Color {
                a: 0.60,
                ..palette::SIDEBAR
            }
        } else {
            palette::SIDEBAR
        }
    }

    pub const fn toolbar_fill(self) -> Color {
        if self.translucent {
            Color {
                a: 0.72,
                ..palette::SIDEBAR
            }
        } else {
            palette::SIDEBAR
        }
    }

    pub const fn inspector_fill(self) -> Color {
        if self.translucent {
            Color {
                a: 0.80,
                ..palette::SURFACE
            }
        } else {
            palette::SURFACE
        }
    }
}

pub fn wallora_theme() -> Theme {
    Theme::custom(
        "Wallora Tahoe Glass".to_string(),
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

pub fn canvas_backdrop_style(appearance: SurfaceAppearance) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(appearance.canvas_fill())),
        ..Default::default()
    }
}

pub fn sidebar_style(appearance: SurfaceAppearance) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(appearance.sidebar_fill())),
        border: Border {
            radius: 0.0.into(),
            width: 1.0,
            color: palette::BORDER_SUBTLE,
        },
        ..Default::default()
    }
}

pub fn toolbar_style(appearance: SurfaceAppearance) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(appearance.toolbar_fill())),
        border: Border {
            radius: 0.0.into(),
            width: 1.0,
            color: palette::BORDER_SUBTLE,
        },
        ..Default::default()
    }
}

pub fn inspector_style(appearance: SurfaceAppearance) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(appearance.inspector_fill())),
        border: Border {
            radius: 14.0.into(),
            width: 1.0,
            color: palette::BORDER_SUBTLE,
        },
        shadow: Shadow {
            color: Color {
                a: 0.36,
                ..Color::BLACK
            },
            offset: Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
        ..Default::default()
    }
}

pub fn bento_card_style() -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(vertical_sheen(
            Color {
                a: 0.96,
                ..palette::SURFACE_RAISED
            },
            Color {
                a: 0.96,
                ..palette::SURFACE
            },
        )),
        border: Border {
            radius: 14.0.into(),
            width: 1.0,
            color: palette::BORDER_SUBTLE,
        },
        shadow: Shadow {
            color: Color {
                a: 0.28,
                ..Color::BLACK
            },
            offset: Vector::new(0.0, 6.0),
            blur_radius: 18.0,
        },
        ..Default::default()
    }
}

pub fn floating_sheet_style() -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(vertical_sheen(
            Color {
                a: 0.97,
                ..palette::SURFACE_RAISED
            },
            Color {
                a: 0.97,
                ..palette::SURFACE_SHEET
            },
        )),
        border: Border {
            radius: 18.0.into(),
            width: 1.0,
            color: palette::BORDER_SPECULAR,
        },
        shadow: Shadow {
            color: Color {
                a: 0.56,
                ..Color::BLACK
            },
            offset: Vector::new(0.0, 18.0),
            blur_radius: 40.0,
        },
        ..Default::default()
    }
}

pub fn hud_pill_style() -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(palette::SCRIM_HUD)),
        border: Border {
            radius: 999.0.into(),
            width: 1.0,
            color: palette::BORDER_SPECULAR,
        },
        shadow: Shadow {
            color: Color {
                a: 0.45,
                ..Color::BLACK
            },
            offset: Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
        ..Default::default()
    }
}

pub fn segmented_track_style() -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(palette::TRACK_RECESSED)),
        border: Border {
            radius: 10.0.into(),
            width: 1.0,
            color: palette::BORDER_SUBTLE,
        },
        ..Default::default()
    }
}

pub fn segmented_item_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let base = button::secondary(theme, status);
        let bg = match (active, status) {
            (true, button::Status::Pressed) => palette::SURFACE,
            (true, _) => palette::SURFACE_RAISED,
            (false, button::Status::Hovered) => Color {
                a: 0.45,
                ..palette::SURFACE_RAISED
            },
            (false, button::Status::Pressed) => Color {
                a: 0.7,
                ..palette::SURFACE
            },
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
                radius: 7.0.into(),
                width: if active { 1.0 } else { 0.0 },
                color: if active {
                    palette::BORDER_SPECULAR
                } else {
                    Color::TRANSPARENT
                },
            },
            shadow: if active {
                Shadow {
                    color: Color {
                        a: 0.25,
                        ..Color::BLACK
                    },
                    offset: Vector::new(0.0, 2.0),
                    blur_radius: 6.0,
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
            (false, button::Status::Hovered) => Color {
                a: 0.08,
                ..Color::WHITE
            },
            (false, button::Status::Pressed) => Color {
                a: 0.13,
                ..Color::WHITE
            },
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
                        a: 0.35,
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
/// `Sign in`, `Apply`). Uses high-contrast `#111116` ink on `#FF7A1A`.
pub fn primary_button_style() -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let base = button::primary(theme, status);
        let bg = match status {
            button::Status::Hovered => palette::ACCENT_HOVER,
            button::Status::Pressed => palette::ACCENT_PRESSED,
            button::Status::Disabled => palette::MUTED,
            button::Status::Active => palette::ACCENT,
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if matches!(status, button::Status::Disabled) {
                palette::TEXT_SECONDARY
            } else {
                palette::CANVAS
            },
            border: Border {
                radius: 999.0.into(),
                width: 1.0,
                color: if matches!(status, button::Status::Disabled) {
                    palette::MUTED
                } else {
                    Color {
                        a: 0.35,
                        ..Color::WHITE
                    }
                },
            },
            shadow: if matches!(status, button::Status::Disabled) {
                Shadow::default()
            } else {
                Shadow {
                    color: Color {
                        a: 0.32,
                        ..palette::ACCENT
                    },
                    offset: Vector::new(0.0, 4.0),
                    blur_radius: 14.0,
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
        let base = button::secondary(theme, status);
        let bg = match (active, status) {
            (true, button::Status::Hovered) => Color {
                a: 0.24,
                ..palette::ACCENT
            },
            (true, button::Status::Pressed) => Color {
                a: 0.28,
                ..palette::ACCENT
            },
            (true, _) => Color {
                a: 0.18,
                ..palette::ACCENT
            },
            (false, button::Status::Hovered) => palette::SURFACE_RAISED,
            (false, button::Status::Pressed) => palette::SURFACE,
            (false, button::Status::Disabled) => palette::TRACK_RECESSED,
            (false, button::Status::Active) => Color {
                a: 0.85,
                ..palette::SURFACE
            },
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: if matches!(status, button::Status::Disabled) {
                palette::TEXT_SECONDARY
            } else {
                palette::TEXT_PRIMARY
            },
            border: Border {
                radius: 9.0.into(),
                width: 1.0,
                color: if active {
                    palette::ACCENT
                } else if matches!(status, button::Status::Hovered) {
                    palette::BORDER_SPECULAR
                } else {
                    palette::BORDER_SUBTLE
                },
            },
            shadow: Shadow::default(),
            ..base
        }
    }
}

pub fn ghost_icon_button_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        let base = button::secondary(theme, status);
        let bg = match (active, status) {
            (true, _) => Color {
                a: 0.18,
                ..palette::ACCENT
            },
            (false, button::Status::Hovered) => Color {
                a: 0.10,
                ..Color::WHITE
            },
            (false, button::Status::Pressed) => Color {
                a: 0.15,
                ..Color::WHITE
            },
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
                radius: 8.0.into(),
                width: if active { 1.0 } else { 0.0 },
                color: if active {
                    Color {
                        a: 0.45,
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
            button::Status::Disabled => palette::TRACK_RECESSED,
            button::Status::Active => Color {
                a: 0.14,
                ..palette::DANGER
            },
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: palette::ERROR_TEXT,
            border: Border {
                radius: 9.0.into(),
                width: 1.0,
                color: Color {
                    a: 0.55,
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

fn input_with_radius(radius: f32) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_theme, status| {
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
            background: Background::Color(palette::TRACK_RECESSED),
            border: Border {
                radius: radius.into(),
                width: border_width,
                color: border_color,
            },
            icon: palette::TEXT_SECONDARY,
            placeholder: palette::TEXT_SECONDARY,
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
    move |_theme| container::Style {
        background: Some(vertical_sheen(
            Color {
                a: 0.96,
                ..palette::SURFACE_RAISED
            },
            Color {
                a: 0.96,
                ..palette::SURFACE
            },
        )),
        border: Border {
            radius: 14.0.into(),
            width: border_width,
            color: resolved_border,
        },
        shadow: Shadow {
            color: Color {
                a: 0.28,
                ..Color::BLACK
            },
            offset: Vector::new(0.0, 6.0),
            blur_radius: 18.0,
        },
        ..Default::default()
    }
}

pub fn subtle_rule_style() -> impl Fn(&Theme) -> rule::Style {
    move |_theme| rule::Style {
        color: palette::BORDER_SUBTLE,
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

pub fn apple_slider_style() -> impl Fn(&Theme, slider::Status) -> slider::Style {
    move |_theme, status| {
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
    move |_theme, status| {
        let (is_toggled, hovered, disabled) = match status {
            toggler::Status::Active { is_toggled } => (is_toggled, false, false),
            toggler::Status::Hovered { is_toggled } => (is_toggled, true, false),
            toggler::Status::Disabled { is_toggled } => (is_toggled, false, true),
        };
        let bg = if disabled {
            palette::TRACK_RECESSED
        } else if is_toggled {
            if hovered {
                palette::ACCENT_HOVER
            } else {
                palette::ACCENT
            }
        } else if hovered {
            palette::SURFACE_RAISED
        } else {
            palette::MUTED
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
    move |_theme| progress_bar::Style {
        background: Background::Color(palette::TRACK_RECESSED),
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
    move |_theme| container::Style {
        text_color: Some(palette::TEXT_PRIMARY),
        background: Some(Background::Color(palette::SCRIM_HUD)),
        border: Border {
            radius: 8.0.into(),
            width: 1.0,
            color: palette::BORDER_SPECULAR,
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
    move |_theme| container::Style {
        background: Some(Background::Color(Color { a: 0.14, ..color })),
        border: Border {
            radius: 10.0.into(),
            width: 1.0,
            color: Color { a: 0.45, ..color },
        },
        ..Default::default()
    }
}

pub fn badge_chip_style(border_color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(palette::SCRIM_HUD)),
        border: Border {
            radius: 999.0.into(),
            width: 1.0,
            color: border_color,
        },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relative_luminance(color: Color) -> f32 {
        fn linear(channel: f32) -> f32 {
            if channel <= 0.03928 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    fn contrast_ratio(a: Color, b: Color) -> f32 {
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

    #[test]
    fn renew_audit_translucent_content_keeps_text_contrast_on_light_and_dark_backdrops() {
        let glass = SurfaceAppearance { translucent: true };
        for desktop in [Color::BLACK, Color::WHITE] {
            let canvas = composite_over(glass.canvas_fill(), desktop);
            for bg in [
                canvas,
                composite_over(glass.sidebar_fill(), canvas),
                composite_over(glass.toolbar_fill(), canvas),
                composite_over(glass.inspector_fill(), canvas),
            ] {
                for ink in [
                    palette::TEXT_PRIMARY,
                    palette::TEXT_SECONDARY,
                    palette::ACCENT,
                    palette::ERROR_TEXT,
                ] {
                    assert!(contrast_ratio(ink, bg) >= 4.5, "{ink:?} on {bg:?}");
                }
            }
        }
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
}
