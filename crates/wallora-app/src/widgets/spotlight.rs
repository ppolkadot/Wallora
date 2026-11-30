use iced::widget::{Id, Space, button, column, container, row, rule, scrollable, text, text_input};
use iced::{Alignment, Element, Length};

use crate::icons::{Icon, icon};
use crate::theme::{
    FONT_MEDIUM, FONT_SEMIBOLD, floating_sheet_style, palette, pill_button_style,
    primary_button_style, secondary_button_style, slim_scrollable_style, spotlight_input_style,
    subtle_rule_style,
};
use crate::widgets::apple_chrome::keycap_badge;
use crate::widgets::focus::{FocusRing, focusable_button, focusable_button_with_radius};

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
            999.0,
        ),
        focusable_button(
            state.close_id.clone(),
            button(icon(Icon::Close, 15.0, palette::TEXT_SECONDARY))
                .padding([8, 10])
                .style(secondary_button_style()),
            Some(state.on_close),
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
        row![text("Syntax:").size(12).color(palette::TEXT_SECONDARY)].spacing(6),
        |r, (token, label)| {
            r.push(focusable_button(
                Id::from(format!("spotlight-token-{label}")),
                button(text(label).size(12).font(FONT_MEDIUM))
                    .padding([5, 9])
                    .style(pill_button_style(false)),
                Some((state.on_insert_token)(token)),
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
                icon(glyph, 16.0, palette::ACCENT),
                text(title)
                    .size(13)
                    .font(FONT_MEDIUM)
                    .color(palette::TEXT_PRIMARY)
                    .width(Length::Fill),
                keycap_badge(hint),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .width(Length::Fill)
        .style(pill_button_style(false));
        actions_col = actions_col.push(focusable_button(id, row_btn, Some(msg)));
    }

    scrollable(
        container(
            column![
                search_bar,
                syntax_chips,
                rule::horizontal(1).style(subtle_rule_style()),
                actions_col,
            ]
            .spacing(12),
        )
        .padding(18)
        .width(Length::Fill)
        .max_width(600.0)
        .style(floating_sheet_style()),
    )
    .style(slim_scrollable_style())
    .into()
}

/// `?` Keyboard Shortcuts cheat-sheet modal rendered with macOS keycaps.
pub fn shortcut_help_overlay<'a, Message: Clone + 'a>(
    close_id: Id,
    on_close: Message,
) -> Element<'a, Message> {
    let entries = [
        ("Ctrl K", "Open Spotlight search & quick jump"),
        ("Ctrl F", "Focus Search route & query bar"),
        ("Space", "Toggle Quick Look Theater on selected tile"),
        ("I", "Toggle Live Right-Side Inspector"),
        ("← / →", "Move grid selection or step in Quick Look"),
        ("Z", "Toggle Fit vs 1:1 Actual Pixels in Quick Look"),
        ("Ctrl =", "Increase interface scale (+10%)"),
        ("Ctrl -", "Decrease interface scale (-10%)"),
        ("Ctrl 0", "Reset interface scale to 100%"),
        ("Ctrl + Scroll", "Resize gallery thumbnails smoothly"),
        ("Ctrl \\", "Collapse or expand navigation sidebar"),
        ("Esc", "Close active sheet or return from Quick Look"),
    ];

    let mut left_col = column![].spacing(8).width(Length::Fill);
    let mut right_col = column![].spacing(8).width(Length::Fill);
    for (idx, (keys, desc)) in entries.into_iter().enumerate() {
        let item = row![
            keycap_badge(keys),
            text(desc)
                .size(12)
                .color(palette::TEXT_PRIMARY)
                .width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        if idx < 6 {
            left_col = left_col.push(item);
        } else {
            right_col = right_col.push(item);
        }
    }

    scrollable(
        container(
            column![
                row![
                    icon(Icon::Keyboard, 18.0, palette::ACCENT),
                    text("Keyboard Shortcuts")
                        .size(18)
                        .font(FONT_SEMIBOLD)
                        .color(palette::TEXT_PRIMARY),
                    Space::new().width(Length::Fill),
                    focusable_button(
                        close_id,
                        button(text("Done").size(12).font(FONT_MEDIUM))
                            .padding([6, 12])
                            .style(pill_button_style(false)),
                        Some(on_close),
                    ),
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                rule::horizontal(1).style(subtle_rule_style()),
                row![left_col, right_col].spacing(20),
            ]
            .spacing(12),
        )
        .padding(20)
        .width(Length::Fill)
        .max_width(680.0)
        .style(floating_sheet_style()),
    )
    .style(slim_scrollable_style())
    .into()
}
