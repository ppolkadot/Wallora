//! The account page is a connection form in Guest mode, an identity and local-session manager
//! when connected. It never paints profile artwork or exposes a stored API key.
use iced::widget::{Id, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length};
use wallora_core::domain::SecretString;
use wallora_core::services::SessionManager;

use super::settings::{PROVIDER_TARGET, preference_row};
use crate::message::{Message, Route};
use crate::theme::{
    FONT_MEDIUM, FONT_SEMIBOLD, destructive_button_style, input_style, palette,
    primary_button_style, secondary_button_style, slim_scrollable_style,
};
use crate::widgets::apple_chrome::settings_group;
use crate::widgets::focus::{FocusRing, focusable_button_with_radius};
use crate::widgets::scroll_chain::page_scroller;

pub const SCROLL_ID: &str = "account-scroll";

pub struct AccountViewState<'a> {
    pub session: &'a SessionManager,
    pub username_input: &'a str,
    pub api_key_input: &'a SecretString,
    pub sign_in_error: Option<&'a str>,
    pub sign_in_busy: bool,
    pub refresh_busy: bool,
    pub content_width: f32,
}

enum Action {
    Primary,
    Secondary,
    Destructive,
}

fn action<'a>(id: Id, label: &'a str, msg: Option<Message>, kind: Action) -> Element<'a, Message> {
    let btn = button(text(label).size(13).font(FONT_MEDIUM)).padding([7, 12]);
    let btn = match kind {
        Action::Primary => btn.style(primary_button_style()),
        Action::Secondary => btn.style(secondary_button_style()),
        Action::Destructive => btn.style(destructive_button_style()),
    };
    focusable_button_with_radius(id, btn, msg, 999.0)
}

fn note<'a>(value: impl Into<String>) -> Element<'a, Message> {
    text(value.into())
        .size(13)
        .color(palette::TEXT_SECONDARY)
        .wrapping(text::Wrapping::WordOrGlyph)
        .into()
}

fn connection_form<'a>(state: &AccountViewState<'a>, another: bool) -> Element<'a, Message> {
    let username = FocusRing::observe_child(
        text_input("Wallhaven username", state.username_input)
            .id(Id::new("account-username-input"))
            .on_input(Message::UsernameChanged)
            .style(input_style())
            .padding([9, 12]),
    );
    let mut key_input = text_input("Paste your API key", state.api_key_input.expose_secret())
        .id(Id::new("account-api-key-input"))
        .secure(true)
        .on_input(Message::ApiKeyChanged)
        .style(input_style())
        .padding([9, 12]);
    if !state.sign_in_busy {
        key_input = key_input.on_submit(Message::SubmitSignIn);
    }
    let mut fields = column![
        text(if another {
            "Connect another account"
        } else {
            "Connect to Wallhaven"
        })
        .size(19)
        .font(FONT_SEMIBOLD),
        column![text("Username").size(13).font(FONT_MEDIUM), username].spacing(5),
        column![
            text("API key").size(13).font(FONT_MEDIUM),
            FocusRing::observe_child(key_input),
            note("Your API key is stored in Windows Credential Manager.")
        ]
        .spacing(5)
    ]
    .spacing(15);
    if let Some(err) = state.sign_in_error {
        fields = fields.push(
            text(err)
                .size(13)
                .color(palette::ERROR_TEXT)
                .wrapping(text::Wrapping::WordOrGlyph),
        );
    }
    fields = fields.push(action(
        Id::new("account-sign-in"),
        if state.sign_in_busy {
            "Verifying…"
        } else {
            "Sign in"
        },
        (!state.sign_in_busy).then_some(Message::SubmitSignIn),
        Action::Primary,
    ));
    // The text fields stay a readable length on desktop, and fill the available width on small screens.
    container(fields)
        .width(Length::Fill)
        .max_width(460.0)
        .into()
}

pub fn view<'a>(state: AccountViewState<'a>) -> Element<'a, Message> {
    let active = state.session.active_account();
    let stacked = state.content_width < 620.0;
    let mut page = column![
        text("Account")
            .size(28)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_PRIMARY)
    ]
    .spacing(24);
    if let Some(acct) = active {
        // The provider's verification is a username/collection match, not a claim that the key was rejected.
        let identity = column![
            text(format!("@{}", acct.username))
                .size(22)
                .font(FONT_SEMIBOLD)
                .wrapping(text::Wrapping::WordOrGlyph),
            text(acct.verification.label()).size(13).font(FONT_MEDIUM),
            note(acct.verification.explanation()),
            action(
                Id::new("account-refresh-verify"),
                if state.refresh_busy {
                    "Refreshing…"
                } else {
                    "Refresh & verify"
                },
                (!state.refresh_busy).then_some(Message::RefreshAccount { reverify: true }),
                Action::Secondary
            )
        ]
        .spacing(8);
        page = page.push(identity);
        let groups = state.session.own_collections();
        let mut provider = vec![
            preference_row(
                stacked,
                "Browse preferences",
                Some("Wallhaven supplies your categories, ratings and default filters."),
                action(
                    Id::new("account-browse-preferences"),
                    "View preferences",
                    Some(Message::SettingsJump(PROVIDER_TARGET)),
                    Action::Secondary,
                ),
            ),
            preference_row(
                stacked,
                "Collections",
                Some(match groups {
                    Some([]) => "No collections returned for this account.",
                    Some(_) => "Your collection names and visibility as returned by Wallhaven.",
                    None => "The collection list has not loaded yet.",
                }),
                action(
                    Id::new("account-open-collections"),
                    "Open collections",
                    Some(Message::Navigate(Route::Collections)),
                    Action::Secondary,
                ),
            ),
        ];
        if let Some(list) = groups {
            for group in list {
                let details = text(format!(
                    "{} items · {} views · {}",
                    group.count,
                    group.views,
                    if group.public { "Public" } else { "Private" }
                ))
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_SECONDARY);
                provider.push(preference_row(
                    stacked,
                    group.label.as_str(),
                    None,
                    details.into(),
                ));
            }
        }
        if !acct.verification.can_access_own_collection_items() {
            provider.push(note("Opening your own collection items and mapping Favorites require a verified username."));
        }
        page = page.push(settings_group("On Wallhaven", None, provider));

        page=page.push(settings_group("On this device",None,vec![
            preference_row(stacked,"Guest session",Some("Browse without sending a key. This account stays saved."),
                action(Id::new("account-switch-to-guest"),"Switch to Guest",Some(Message::SwitchToGuest),Action::Secondary)),
            preference_row(stacked,"Remove this sign-in",Some("Signs out here and clears this account’s saved key and local account caches."),
                action(Id::new("account-sign-out"),"Sign out",Some(Message::SignOut),Action::Destructive))
        ]));
    } else {
        page = page.push(
            column![
                text("Browsing as Guest").size(19).font(FONT_SEMIBOLD),
                note("Wallora isn’t sending an API key. You can browse without signing in.")
            ]
            .spacing(5),
        );
        if state.session.can_sign_in() && state.session.accounts().is_empty() {
            page = page.push(connection_form(&state, false));
        } else if !state.session.can_sign_in() {
            page = page.push(note(
                "Sign-in is unavailable because local account storage could not be opened.",
            ));
        }
    }

    // Saved keys are never loaded into the form. Switching and signing out keep separate controls.
    let active_id = active.map(|x| &x.id);
    let saved = state
        .session
        .accounts()
        .iter()
        .filter(|x| Some(&x.id) != active_id)
        .map(|x| {
            row![
                column![
                    text(format!("@{}", x.username))
                        .size(14)
                        .font(FONT_MEDIUM)
                        .wrapping(text::Wrapping::WordOrGlyph),
                    note(x.verification.label())
                ]
                .spacing(3)
                .width(Length::Fill),
                action(
                    Id::from(format!("account-switch-{}", x.id.as_str())),
                    "Switch",
                    Some(Message::SwitchAccount(x.id.clone())),
                    Action::Secondary
                )
            ]
            .align_y(Alignment::Center)
            .spacing(12)
            .into()
        })
        .collect::<Vec<_>>();
    if !saved.is_empty() {
        page = page.push(settings_group("Saved accounts", None, saved));
    }
    if state.session.can_sign_in() && (active.is_some() || !state.session.accounts().is_empty()) {
        page = page.push(connection_form(&state, true));
    }
    page_scroller(
        Id::new(SCROLL_ID),
        scrollable(
            container(
                container(page)
                    .padding([4, 6])
                    .width(Length::Fill)
                    .max_width(850.0),
            )
            .center_x(Length::Fill),
        )
        .id(Id::new(SCROLL_ID))
        .style(slim_scrollable_style())
        .height(Length::Fill),
    )
    .into()
}
