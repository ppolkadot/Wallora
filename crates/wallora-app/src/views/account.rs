use iced::widget::{
    Id, Space, button, column, container, row, scrollable, stack, text, text_input,
};
use iced::{Alignment, Border, Color, Element, Length};
use wallora_core::domain::SecretString;
use wallora_core::services::SessionManager;

use crate::icons::{Icon, icon};
use crate::message::{Message, Route};
use crate::theme::{
    FONT_MEDIUM, FONT_MONO, FONT_SEMIBOLD, badge_chip_style, bento_card_style,
    destructive_button_style, input_style, palette, primary_button_style, secondary_button_style,
    slim_scrollable_style,
};
use crate::widgets::apple_chrome::settings_group;
use crate::widgets::aurora_shader::aurora_box;
use crate::widgets::focus::{FocusRing, focusable_button_with_radius};

pub struct AccountViewState<'a> {
    pub session: &'a SessionManager,
    pub username_input: &'a str,
    pub api_key_input: &'a SecretString,
    pub sign_in_busy: bool,
    pub refresh_busy: bool,
    pub solid_fallback: bool,
}

pub fn view<'a>(state: AccountViewState<'a>) -> Element<'a, Message> {
    let mut content = column![
        row![
            column![
                text("Account")
                    .size(24)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_PRIMARY),
                text("Manage your Wallhaven API key session.")
                    .size(13)
                    .color(palette::TEXT_SECONDARY),
            ]
            .spacing(4)
            .width(Length::Fill),
            container(
                row![
                    icon(Icon::Shield, 12.0, palette::SUCCESS),
                    text("Windows Credential Manager")
                        .size(11)
                        .font(FONT_MEDIUM)
                        .color(palette::SUCCESS),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([5, 10])
            .style(badge_chip_style(palette::SUCCESS)),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    ]
    .spacing(16)
    .width(Length::Fill);

    if let Some(account) = state.session.active_account() {
        let verification_color = if account.verification.is_verified() {
            palette::SUCCESS
        } else {
            palette::WARNING
        };
        let initial = account
            .username
            .chars()
            .next()
            .unwrap_or('W')
            .to_ascii_uppercase()
            .to_string();
        let monogram = container(
            text(initial)
                .size(20)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_PRIMARY),
        )
        .width(Length::Fixed(46.0))
        .height(Length::Fixed(46.0))
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .style(|_| container::Style {
            background: Some(Color::from_rgba(1.0, 0.478, 0.102, 0.25).into()),
            border: Border {
                color: Color::from_rgba(1.0, 0.478, 0.102, 0.65),
                width: 1.0,
                radius: 999.0.into(),
            },
            ..Default::default()
        });

        let hero_colors = [
            Color::from_rgb8(0x1D, 0x2B, 0x45),
            Color::from_rgb8(0x28, 0x1E, 0x3D),
            Color::from_rgb8(0xFF, 0x7A, 0x1A),
            Color::from_rgb8(0x16, 0x22, 0x38),
            Color::from_rgb8(0x12, 0x16, 0x22),
        ];

        let hero_banner = container(
            stack![
                aurora_box(hero_colors, 12.0, 0.45, 0.2, state.solid_fallback),
                container(
                    row![
                        monogram,
                        column![
                            row![
                                text(format!("@{}", account.username))
                                    .size(18)
                                    .font(FONT_SEMIBOLD)
                                    .color(palette::TEXT_PRIMARY),
                                container(
                                    text(account.verification.label())
                                        .size(11)
                                        .font(FONT_SEMIBOLD)
                                        .color(verification_color),
                                )
                                .padding([2, 8])
                                .style(badge_chip_style(verification_color)),
                            ]
                            .spacing(8)
                            .align_y(Alignment::Center),
                            text(format!(
                                "Session generation {} · Account {}",
                                state.session.scope().generation,
                                account.id.as_str()
                            ))
                            .size(11)
                            .font(FONT_MONO)
                            .color(palette::TEXT_SECONDARY),
                        ]
                        .spacing(4)
                        .width(Length::Fill),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .padding(14)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_y(Length::Fill),
            ]
            .width(Length::Fill)
            .height(Length::Fixed(78.0)),
        )
        .width(Length::Fill)
        .style(|_| container::Style {
            border: Border {
                color: palette::BORDER_SUBTLE,
                width: 1.0,
                radius: 12.0.into(),
            },
            ..Default::default()
        });

        let actions = row![
            focusable_button_with_radius(
                Id::new("account-refresh-verify"),
                button(
                    row![
                        icon(Icon::Refresh, 13.0, palette::TEXT_PRIMARY),
                        text(if state.refresh_busy {
                            "Refreshing…"
                        } else {
                            "Refresh & verify"
                        })
                        .size(12)
                        .font(FONT_MEDIUM),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding([7, 13])
                .style(secondary_button_style()),
                (!state.refresh_busy).then_some(Message::RefreshAccount { reverify: true }),
                9.0,
            ),
            focusable_button_with_radius(
                Id::new("account-switch-to-guest"),
                button(text("Switch to Guest").size(12).font(FONT_MEDIUM))
                    .padding([7, 13])
                    .style(secondary_button_style()),
                Some(Message::SwitchToGuest),
                9.0,
            ),
            Space::new().width(Length::Fill),
            focusable_button_with_radius(
                Id::new("account-sign-out"),
                button(text("Sign out").size(12).font(FONT_SEMIBOLD))
                    .padding([7, 14])
                    .style(destructive_button_style()),
                Some(Message::SignOut),
                9.0,
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(6);

        let mut own_col = column![
            row![
                text("Own collections (list only)")
                    .size(14)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_PRIMARY)
                    .width(Length::Fill),
                focusable_button_with_radius(
                    Id::new("account-open-collections"),
                    button(
                        row![
                            icon(Icon::Folder, 12.0, palette::TEXT_PRIMARY),
                            text("Open Collections").size(12).font(FONT_MEDIUM),
                        ]
                        .spacing(6)
                        .align_y(Alignment::Center),
                    )
                    .padding([5, 11])
                    .style(secondary_button_style()),
                    Some(Message::Navigate(Route::Collections)),
                    8.0,
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        ]
        .spacing(6);

        match state.session.own_collections() {
            Some([]) => {
                own_col = own_col.push(
                    text("No collections returned for this account.")
                        .size(12)
                        .color(palette::TEXT_SECONDARY),
                );
            }
            Some(list) => {
                for col in list {
                    let visibility = if col.public { "Public" } else { "Private" };
                    own_col = own_col.push(
                        row![
                            icon(Icon::Folder, 12.0, palette::TEXT_SECONDARY),
                            text(col.label.as_str())
                                .size(12)
                                .font(FONT_MEDIUM)
                                .color(palette::TEXT_PRIMARY)
                                .width(Length::Fill),
                            text(format!(
                                "{} items · {} views · {visibility}",
                                col.count, col.views
                            ))
                            .size(11)
                            .font(FONT_MONO)
                            .color(palette::TEXT_SECONDARY),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    );
                }
            }
            None => {
                own_col = own_col.push(
                    text("Own collection list not loaded yet.")
                        .size(12)
                        .color(palette::TEXT_SECONDARY),
                );
            }
        }
        if !account.verification.can_access_own_collection_items() {
            own_col = own_col.push(
                text("Own collection items and Favorites mapping require a verified username.")
                    .size(12)
                    .color(palette::WARNING),
            );
        }

        content = content.push(
            container(
                column![
                    hero_banner,
                    text(account.verification.explanation())
                        .size(12)
                        .color(palette::TEXT_SECONDARY),
                    actions,
                    own_col,
                ]
                .spacing(12),
            )
            .padding(16)
            .width(Length::Fill)
            .style(bento_card_style()),
        );
    } else {
        content = content.push(
            container(
                row![
                    icon(Icon::User, 22.0, palette::TEXT_SECONDARY),
                    column![
                        text("Browsing as Guest")
                            .size(16)
                            .font(FONT_SEMIBOLD)
                            .color(palette::TEXT_PRIMARY),
                        text("Guest sessions never send an API key. Sign in below with your Wallhaven username and API key.")
                            .size(12)
                            .color(palette::TEXT_SECONDARY),
                    ]
                    .spacing(3),
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            )
            .padding(16)
            .width(Length::Fill)
            .style(bento_card_style()),
        );
    }

    let active_id = state.session.active_account().map(|a| &a.id);
    let other_accounts: Vec<_> = state
        .session
        .accounts()
        .iter()
        .filter(|a| Some(&a.id) != active_id)
        .collect();
    if !other_accounts.is_empty() {
        let mut switcher_rows: Vec<Element<'a, Message>> = Vec::new();
        for acct in other_accounts {
            switcher_rows.push(
                row![
                    icon(Icon::User, 14.0, palette::TEXT_SECONDARY),
                    column![
                        text(format!("@{}", acct.username))
                            .size(13)
                            .font(FONT_MEDIUM)
                            .color(palette::TEXT_PRIMARY),
                        text(acct.verification.label())
                            .size(11)
                            .color(palette::TEXT_SECONDARY),
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    focusable_button_with_radius(
                        Id::from(format!("account-switch-{}", acct.id.as_str())),
                        button(text("Switch").size(12).font(FONT_MEDIUM))
                            .padding([6, 12])
                            .style(secondary_button_style()),
                        Some(Message::SwitchAccount(acct.id.clone())),
                        8.0,
                    ),
                ]
                .spacing(10)
                .align_y(Alignment::Center)
                .into(),
            );
        }
        content = content.push(settings_group("Saved Accounts", None, switcher_rows));
    }

    if state.session.can_sign_in() {
        let sign_in_btn = focusable_button_with_radius(
            Id::new("account-sign-in"),
            button(
                text(if state.sign_in_busy {
                    "Verifying…"
                } else {
                    "Sign in"
                })
                .size(13)
                .font(FONT_SEMIBOLD),
            )
            .padding([8, 18])
            .style(primary_button_style()),
            (!state.sign_in_busy).then_some(Message::SubmitSignIn),
            9.0,
        );

        let form = container(
            column![
                text("Sign in with Wallhaven API key")
                    .size(16)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_PRIMARY),
                text("Username")
                    .size(12)
                    .font(FONT_MEDIUM)
                    .color(palette::TEXT_SECONDARY),
                FocusRing::observe_child(
                    text_input("Wallhaven username", state.username_input)
                        .id(Id::new("account-username-input"))
                        .on_input(Message::UsernameChanged)
                        .style(input_style())
                        .padding(8),
                ),
                text("API key")
                    .size(12)
                    .font(FONT_MEDIUM)
                    .color(palette::TEXT_SECONDARY),
                FocusRing::observe_child(
                    text_input("Paste your API key", state.api_key_input.expose_secret())
                        .id(Id::new("account-api-key-input"))
                        .secure(true)
                        .on_input(Message::ApiKeyChanged)
                        .on_submit(Message::SubmitSignIn)
                        .style(input_style())
                        .padding(8),
                ),
                sign_in_btn,
            ]
            .spacing(8),
        )
        .padding(16)
        .width(Length::Fill)
        .style(bento_card_style());

        content = content.push(form);
    }

    scrollable(
        container(container(content).width(Length::Fill).max_width(720.0))
            .width(Length::Fill)
            .center_x(Length::Fill),
    )
    .style(slim_scrollable_style())
    .height(Length::Fill)
    .into()
}
