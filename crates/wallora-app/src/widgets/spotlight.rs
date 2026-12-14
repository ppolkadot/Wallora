use iced::widget::{Id, Space, button, column, container, row, rule, scrollable, text, text_input};
use iced::{Alignment, Element, Length};

use crate::icons::{Icon, icon};
use crate::theme::{
    FONT_MEDIUM, FONT_SEMIBOLD, floating_sheet_style, palette, pill_button_style,
    primary_button_style, secondary_button_style, slim_scrollable_style, spotlight_input_style,
    subtle_rule_style,
};
use crate::widgets::apple_chrome::button_glyph;
use crate::widgets::apple_chrome::keycap_badge;
use crate::widgets::focus::{FocusRing, focusable_button_with_radius};
use crate::widgets::scroll_chain::smooth;

pub struct SpotlightViewState<'a, Message> {
    pub input_id: &'a Id,
    pub close_id: &'a Id,
    pub query: &'a str,
    pub on_query_change: fn(String) -> Message,
    pub on_submit: Message,
    pub on_close: Message,
    pub on_insert_token: fn(&'static str) -> Message,
    pub quick_actions: Vec<(Id, Icon, &'a str, &'a str, Message)>,
}

/// Global `Ctrl+K` macOS Spotlight command & wallpaper search overlay.
pub fn spotlight_overlay<'a, Message: Clone + 'a>(
    state: SpotlightViewState<'a, Message>,
) -> Element<'a, Message> {
    let search_field = FocusRing::observe_child(
        text_input(
            "Search Wallhaven tags, +require, -exclude, @user, type:png, like:ID…",
            state.query,
        )
        .id(state.input_id.clone())
        .on_input(state.on_query_change)
        .on_submit(state.on_submit.clone())
        .style(spotlight_input_style())
        .padding([10, 12])
        .size(15)
        .width(Length::Fill),
    );

    let search_bar = row![
        icon(Icon::Search, 18.0, palette::ACCENT),
        search_field,
        focusable_button_with_radius(
            Id::new("spotlight-submit"),
            button(text("Search").size(13).font(FONT_SEMIBOLD))
                .padding([9, 16])
                .style(primary_button_style()),
            Some(state.on_submit),
            999.0
        ),
        focusable_button_with_radius(
            state.close_id.clone(),
            button(button_glyph(Icon::Close, 15.0))
                .padding([8, 10])
                .style(secondary_button_style()),
            Some(state.on_close),
            999.0
        ),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let syntax_chips = [
        ("+", "+require"),
        ("-", "-exclude"),
        ("@", "@uploader"),
        ("type:png", "type:png"),
        ("like:", "like:id"),
    ]
    .into_iter()
    .fold(
        row![
            text("Syntax:")
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_SECONDARY)
        ]
        .spacing(6),
        |r, (token, label)| {
            r.push(focusable_button_with_radius(
                Id::from(format!("spotlight-token-{label}")),
                button(text(label).size(12).font(FONT_SEMIBOLD))
                    .padding([7, 10])
                    .style(pill_button_style(false)),
                Some((state.on_insert_token)(token)),
                999.0,
            ))
        },
    )
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

    let mut actions_col = column![
        text("QUICK JUMP & COMMANDS")
            .size(11)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_SECONDARY),
    ]
    .spacing(6);

    for (id, glyph, title, hint, msg) in state.quick_actions {
        let row_btn = button(
            row![
                button_glyph(glyph, 16.0),
                text(title).size(13).font(FONT_MEDIUM).width(Length::Fill),
                keycap_badge(hint),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(pill_button_style(false));
        actions_col = actions_col.push(focusable_button_with_radius(id, row_btn, Some(msg), 999.0));
    }

    sheet_card(
        column![
            search_bar,
            syntax_chips,
            rule::horizontal(1).style(subtle_rule_style()),
            actions_col,
        ]
        .spacing(12),
        18,
        600.0,
    )
}

/// Scrolling body of a sheet. The shell wraps the result in one floating glass panel, so the
/// panel hugs exactly the card (`max_width` wide, as tall as the content or the window allows).
pub fn sheet_card<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    padding: u16,
    max_width: f32,
) -> Element<'a, Message> {
    container(smooth(
        scrollable(
            container(content)
                .padding(padding)
                .width(Length::Fill)
                .style(floating_sheet_style()),
        )
        .width(Length::Fill)
        .style(slim_scrollable_style()),
    ))
    .width(Length::Fill)
    .max_width(max_width)
    .into()
}

/// Every shortcut the keyboard subscription and the focused widgets act on, as (keys, effect).
pub const SHORTCUT_HELP_ENTRIES: [(&str, &str); 19] = [
    ("Ctrl K", "Open Spotlight search & quick jump"),
    ("Ctrl F", "Focus Search route & query bar"),
    ("?", "Open or close this shortcut list"),
    ("Tab / Shift Tab", "Move keyboard focus forward or back"),
    ("← / →", "Move grid selection or step in Quick Look"),
    ("↑ / ↓", "Move grid selection up or down a row"),
    ("PgUp / PgDn", "Move grid selection a page at a time"),
    ("Home / End", "Jump to the first or last tile"),
    ("Enter", "Open the selected wallpaper"),
    ("Space", "Toggle Quick Look Theater on selected tile"),
    ("R", "Retry the selected tile's failed thumbnail"),
    ("I", "Toggle Live Right-Side Inspector"),
    ("[ / ]", "Previous or next wallpaper in Detail"),
    ("Z", "Toggle Fit vs 1:1 Actual Pixels in Quick Look"),
    (
        "Ctrl = / Ctrl -",
        "Increase or decrease interface scale (10%)",
    ),
    ("Ctrl 0", "Reset interface scale to 100%"),
    ("Ctrl + Scroll", "Resize gallery thumbnails smoothly"),
    ("Ctrl \\", "Collapse or expand navigation sidebar"),
    ("Esc", "Close active sheet or return from Quick Look"),
];

/// `?` Keyboard Shortcuts cheat-sheet modal rendered with macOS keycaps. Narrow windows stack
/// the entries in one column; the sheet scrolls, so every entry stays reachable on short ones.
pub fn shortcut_help_overlay<'a, Message: Clone + 'a>(
    close_id: Id,
    on_close: Message,
    compact: bool,
) -> Element<'a, Message> {
    let item = |keys: &'a str, desc: &'a str| {
        row![
            keycap_badge(keys),
            text(desc)
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_PRIMARY)
                .width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
    };

    let entries: Element<'a, Message> = if compact {
        let mut col = column![].spacing(8).width(Length::Fill);
        for (keys, desc) in SHORTCUT_HELP_ENTRIES {
            col = col.push(item(keys, desc));
        }
        col.into()
    } else {
        let split = SHORTCUT_HELP_ENTRIES.len().div_ceil(2);
        let mut left_col = column![].spacing(8).width(Length::Fill);
        let mut right_col = column![].spacing(8).width(Length::Fill);
        for (idx, (keys, desc)) in SHORTCUT_HELP_ENTRIES.into_iter().enumerate() {
            if idx < split {
                left_col = left_col.push(item(keys, desc));
            } else {
                right_col = right_col.push(item(keys, desc));
            }
        }
        row![left_col, right_col].spacing(20).into()
    };

    sheet_card(
        column![
            row![
                icon(Icon::Keyboard, 18.0, palette::ACCENT),
                text("Keyboard Shortcuts")
                    .size(18)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_PRIMARY),
                Space::new().width(Length::Fill),
                focusable_button_with_radius(
                    close_id,
                    button(text("Done").size(12).font(FONT_SEMIBOLD))
                        .padding([6, 12])
                        .style(pill_button_style(false)),
                    Some(on_close),
                    999.0
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            rule::horizontal(1).style(subtle_rule_style()),
            entries,
        ]
        .spacing(12),
        if compact { 14 } else { 20 },
        680.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{GlassAppearance, glass};
    use crate::widgets::glass_shader::{GlassCtx, glass_panel};
    use iced::advanced::layout;
    use iced::advanced::renderer::Headless;
    use iced::advanced::widget::Tree;
    use iced::{Font, Pixels, Size};

    fn layout_size(element: &mut Element<'static, ()>, available: Size) -> Size {
        let renderer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime")
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .expect("tiny-skia");
        let mut tree = Tree::new(&*element);
        element
            .as_widget_mut()
            .layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, available),
            )
            .size()
    }

    #[test]
    fn a_sheet_card_hugs_its_content_so_the_glass_matches_the_card() {
        let ctx = GlassCtx::new(GlassAppearance::default());
        let body: Element<'static, ()> = Space::new().height(Length::Fixed(120.0)).into();
        let mut sheet: Element<'static, ()> = glass_panel(sheet_card(body, 18, 600.0), ctx)
            .radius(glass::RADIUS_SHEET)
            .into();
        let size = layout_size(&mut sheet, Size::new(1000.0, 800.0));
        // Wide windows get exactly max_width, not the whole window.
        assert_eq!(size.width, 600.0);
        // The card is as tall as its content plus padding, not as tall as the window.
        assert!(
            size.height >= 120.0 + 36.0 && size.height < 400.0,
            "{size:?}"
        );
        // Narrow windows shrink the card instead of overflowing.
        let narrow = layout_size(&mut sheet, Size::new(420.0, 800.0));
        assert_eq!(narrow.width, 420.0);
    }

    #[test]
    fn a_tall_sheet_scrolls_inside_the_window_instead_of_growing_past_it() {
        let ctx = GlassCtx::new(GlassAppearance::default());
        let tall: Element<'static, ()> = Space::new().height(Length::Fixed(2000.0)).into();
        let mut sheet: Element<'static, ()> = glass_panel(sheet_card(tall, 18, 600.0), ctx).into();
        let size = layout_size(&mut sheet, Size::new(1000.0, 500.0));
        assert!(size.height <= 500.0, "{size:?}");
    }
}
