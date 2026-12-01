use iced::widget::{Id, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length};
use wallora_core::domain::{CollectionSummary, Purity, PurityMask, Wallpaper};
use wallora_core::services::{
    CollectionListStatus, CollectionSource, CollectionUnsupportedAction, CollectionsController,
    OwnCollectionsListStatus, OwnItemsBlockedReason, SelectedCollection,
};

use crate::icons::{Icon, icon};
use crate::message::{GalleryKind, Message, Route};
use crate::theme::{
    FONT_MEDIUM, FONT_MONO, FONT_REGULAR, FONT_SEMIBOLD, badge_chip_style, bento_card_style,
    card_style, input_style, palette, pill_button_style, primary_button_style,
    secondary_button_style, slim_scrollable_style, status_tint_style,
};
use crate::widgets::apple_chrome::{handoff_disclosure_row, toolbar_pill_button};
use crate::widgets::focus::{FocusRing, focusable_button, focusable_button_with_radius};
use crate::widgets::gallery_grid::{self, GalleryGridView, GridMetrics};
use crate::widgets::thumbnail::ThumbnailViewState;

pub const COLLECTIONS_SIDEBAR_WIDTH: f32 = 280.0;

pub struct CollectionsViewState<'a, F>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    pub controller: &'a CollectionsController,
    pub username_input: &'a str,
    pub username_input_id: &'a Id,
    pub username_error: Option<&'a str>,
    pub selectable_purity: PurityMask,
    pub is_guest: bool,
    pub offline_cached_visible: bool,
    pub compact_width: bool,
    pub compact_height: bool,
    pub refresh_busy: bool,
    pub scrollable_id: &'a Id,
    pub gallery_focus_id: &'a Id,
    pub retry_focus_id: &'a Id,
    pub metrics: &'a GridMetrics,
    pub selected_tile: Option<usize>,
    pub hovered: Option<usize>,
    pub hover_scale: f32,
    pub tile_fit_cover: bool,
    pub always_show_meta: bool,
    pub solid_fallback: bool,
    pub thumbnail_state: F,
}

pub fn view<'a, F>(state: CollectionsViewState<'a, F>) -> Element<'a, Message>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    let header = row![
        text("Collections")
            .size(if state.compact_height { 19 } else { 22 })
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_PRIMARY),
        text("Browse your verified collections and public collections (read-only).")
            .size(12)
            .color(palette::TEXT_SECONDARY),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(4);

    let compact_width = state.compact_width;
    let compact_height = state.compact_height;
    let sidebar = build_sidebar(&state);
    let main_pane = build_main_pane(state);

    let body: Element<'a, Message> = if compact_width {
        column![
            container(
                scrollable(sidebar)
                    .style(slim_scrollable_style())
                    .height(Length::Fill),
            )
            .width(Length::Fill)
            .height(Length::Fixed(if compact_height { 140.0 } else { 220.0 })),
            container(main_pane)
                .width(Length::Fill)
                .height(Length::Fill),
        ]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else {
        row![
            container(
                scrollable(sidebar)
                    .style(slim_scrollable_style())
                    .height(Length::Fill),
            )
            .width(Length::Fixed(COLLECTIONS_SIDEBAR_WIDTH))
            .height(Length::Fill),
            container(main_pane)
                .width(Length::Fill)
                .height(Length::Fill),
        ]
        .spacing(14)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };

    column![header, body]
        .spacing(if compact_height { 8 } else { 12 })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn build_sidebar<'a, F>(state: &CollectionsViewState<'a, F>) -> Element<'a, Message>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    column![
        build_my_collections_card(state),
        build_browse_user_card(state),
        build_manage_handoff_card(),
    ]
    .spacing(12)
    .width(Length::Fill)
    .into()
}

fn build_my_collections_card<'a, F>(state: &CollectionsViewState<'a, F>) -> Element<'a, Message>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    let mut col = column![].spacing(8);

    if let Some(account) = state.controller.own_account() {
        let refresh_btn = focusable_button(
            Id::new("collections-own-refresh"),
            button(
                text(if state.refresh_busy {
                    "Refreshing..."
                } else {
                    "Refresh"
                })
                .size(12),
            )
            .padding([4, 10])
            .style(pill_button_style(false)),
            (!state.refresh_busy).then_some(Message::RefreshAccount { reverify: true }),
        );

        col = col.push(
            row![
                text("My Collections")
                    .size(16)
                    .color(palette::TEXT_PRIMARY)
                    .width(Length::Fill),
                refresh_btn,
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );

        let items_allowed = account.verification.can_access_own_collection_items();
        if !items_allowed {
            let mut gate_actions = row![focusable_button(
                Id::new("collections-own-gate-account"),
                button(text("Open Account").size(12))
                    .padding([5, 10])
                    .style(pill_button_style(false)),
                Some(Message::Navigate(Route::Account)),
            )]
            .spacing(8);
            let verify_btn = focusable_button(
                Id::new("collections-own-gate-verify"),
                button(
                    text(if state.refresh_busy {
                        "Verifying..."
                    } else {
                        "Retry verification"
                    })
                    .size(12),
                )
                .padding([5, 10])
                .style(pill_button_style(false)),
                (!state.refresh_busy).then_some(Message::RefreshAccount { reverify: true }),
            );
            gate_actions = gate_actions.push(verify_btn);

            col = col.push(
                container(
                    column![
                        text(format!("Items locked: {}", account.verification.label()))
                            .size(12)
                            .color(palette::WARNING),
                        text(account.verification.explanation())
                            .size(11)
                            .color(palette::TEXT_SECONDARY),
                        gate_actions.wrap().vertical_spacing(6),
                    ]
                    .spacing(6),
                )
                .padding(10)
                .width(Length::Fill)
                .style(card_style(palette::WARNING, 1.0)),
            );
        }

        match state.controller.own_collections_status() {
            OwnCollectionsListStatus::SignedOut => {}
            OwnCollectionsListStatus::NotLoaded => {
                col = col.push(
                    text("Own collection list not loaded yet.")
                        .size(12)
                        .color(palette::TEXT_SECONDARY),
                );
            }
            OwnCollectionsListStatus::Empty => {
                col = col.push(
                    text("No collections returned for this account.")
                        .size(12)
                        .color(palette::TEXT_SECONDARY),
                );
            }
            OwnCollectionsListStatus::Ready => {
                for entry in state.controller.own_collections().unwrap_or_default() {
                    let display_label = state.controller.display_own_collection_label(entry);
                    let selected = matches!(
                        state.controller.selected_collection(),
                        Some(SelectedCollection {
                            source: CollectionSource::Own { .. },
                            collection_id,
                            ..
                        }) if *collection_id == entry.id
                    );
                    col = col.push(collection_list_item(
                        Id::from(format!("collections-own-item-{}", entry.id)),
                        entry,
                        display_label,
                        selected,
                        !items_allowed,
                        Message::CollectionsSelectOwn(entry.id),
                    ));
                }
            }
        }
    } else {
        col = col.push(text("My Collections").size(16).color(palette::TEXT_PRIMARY));
        col = col.push(
            text("Sign in with a verified Wallhaven account to list your collections and view private items.")
                .size(12)
                .color(palette::TEXT_SECONDARY),
        );
        col = col.push(focusable_button(
            Id::new("collections-signed-out-account"),
            button(text("Open Account").size(12))
                .padding([6, 12])
                .style(pill_button_style(false)),
            Some(Message::Navigate(Route::Account)),
        ));
    }

    container(col)
        .padding(12)
        .width(Length::Fill)
        .style(bento_card_style())
        .into()
}

fn build_browse_user_card<'a, F>(state: &CollectionsViewState<'a, F>) -> Element<'a, Message>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    let load_label = if state.controller.is_loading_user_collections() {
        "Loading…"
    } else {
        "Load"
    };

    let input_row = row![
        FocusRing::observe_child(
            text_input("Wallhaven username", state.username_input)
                .id(state.username_input_id.clone())
                .on_input(Message::CollectionsUsernameChanged)
                .on_submit(Message::CollectionsLoadUser)
                .style(input_style())
                .padding(6)
                .width(Length::Fill),
        ),
        focusable_button(
            Id::new("collections-load-user"),
            button(text(load_label).size(12).font(FONT_SEMIBOLD))
                .padding([6, 12])
                .style(primary_button_style()),
            Some(Message::CollectionsLoadUser),
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center);

    let mut col = column![
        text("Public User Collections")
            .size(15)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_PRIMARY),
        text("List public collections for any Wallhaven username.")
            .size(12)
            .color(palette::TEXT_SECONDARY),
        input_row,
    ]
    .spacing(8);

    if let Some(err) = state.username_error {
        col = col.push(text(err).size(12).color(palette::ERROR_TEXT));
    }

    match state.controller.user_collections_status() {
        CollectionListStatus::Idle => {
            col = col.push(
                text("Enter a username and click Load to browse public collections.")
                    .size(12)
                    .color(palette::TEXT_SECONDARY),
            );
        }
        CollectionListStatus::Loading => {
            col = col.push(
                text("Loading public collections…")
                    .size(12)
                    .color(palette::TEXT_SECONDARY),
            );
        }
        CollectionListStatus::Empty => {
            let who = state.controller.browsed_username().unwrap_or("This user");
            col = col.push(
                text(format!("{who} has no public collections."))
                    .size(12)
                    .color(palette::TEXT_SECONDARY),
            );
        }
        CollectionListStatus::Failed(err) => {
            col = col.push(
                column![
                    text(err.user_message()).size(12).color(palette::ERROR_TEXT),
                    focusable_button(
                        Id::new("collections-retry-user-list"),
                        button(text("Retry").size(12).font(FONT_MEDIUM))
                            .padding([5, 12])
                            .style(secondary_button_style()),
                        Some(Message::CollectionsRetryUserList),
                    ),
                ]
                .spacing(6),
            );
        }
        CollectionListStatus::Ready => {
            if let Some(username) = state.controller.browsed_username() {
                col = col.push(
                    text(format!("Public collections for @{username}"))
                        .size(12)
                        .font(FONT_MEDIUM)
                        .color(palette::TEXT_SECONDARY),
                );
            }
            for entry in state.controller.user_collections() {
                let selected = matches!(
                    state.controller.selected_collection(),
                    Some(SelectedCollection {
                        source: CollectionSource::PublicUser { username },
                        collection_id,
                        ..
                    }) if *collection_id == entry.id
                        && state
                            .controller
                            .browsed_username()
                            .is_some_and(|u| u.eq_ignore_ascii_case(username))
                );
                col = col.push(collection_list_item(
                    Id::from(format!("collections-user-item-{}", entry.id)),
                    entry,
                    entry.label.as_str(),
                    selected,
                    false,
                    Message::CollectionsSelectUserCollection(entry.id),
                ));
            }
        }
    }

    container(col)
        .padding(12)
        .width(Length::Fill)
        .style(bento_card_style())
        .into()
}

fn build_manage_handoff_card<'a>() -> Element<'a, Message> {
    container(handoff_disclosure_row(
        Id::new("collections-manage-handoff"),
        CollectionUnsupportedAction::ManageCollections.title(),
        CollectionUnsupportedAction::ManageCollections.explanation(),
        CollectionUnsupportedAction::ManageCollections.label(),
        Message::CollectionsOpenManageHandOff,
    ))
    .padding(2)
    .width(Length::Fill)
    .style(bento_card_style())
    .into()
}

fn collection_list_item<'a>(
    focus_id: Id,
    summary: &'a CollectionSummary,
    display_label: &'a str,
    selected: bool,
    locked: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let (visibility_text, visibility_color) = if summary.public {
        ("Public", palette::SUCCESS)
    } else {
        ("Private", palette::WARNING)
    };

    let label_font = if selected {
        FONT_SEMIBOLD
    } else {
        FONT_REGULAR
    };
    let mut top_row = row![
        icon(
            Icon::Folder,
            13.0,
            if selected {
                palette::TEXT_PRIMARY
            } else {
                palette::TEXT_SECONDARY
            }
        ),
        text(display_label)
            .size(13)
            .font(label_font)
            .color(palette::TEXT_PRIMARY)
            .width(Length::Fill),
        container(
            text(visibility_text)
                .size(10)
                .font(FONT_SEMIBOLD)
                .color(visibility_color)
        )
        .padding([2, 6])
        .style(badge_chip_style(visibility_color)),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if locked {
        top_row = top_row.push(icon(Icon::Lock, 12.0, palette::WARNING));
    }

    let meta_row = text(format!(
        "{} items  ·  {} views",
        summary.count, summary.views
    ))
    .size(11)
    .font(FONT_MONO)
    .color(palette::TEXT_SECONDARY);

    focusable_button_with_radius(
        focus_id,
        button(column![top_row, meta_row].spacing(3).width(Length::Fill))
            .padding([8, 10])
            .width(Length::Fill)
            .style(pill_button_style(selected)),
        Some(on_press),
        9.0,
    )
}

fn build_main_pane<'a, F>(state: CollectionsViewState<'a, F>) -> Element<'a, Message>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    if let Some(selected) = state.controller.selected_collection() {
        let source_badge = match &selected.source {
            CollectionSource::Own { username, .. } => format!("My collection (@{username})"),
            CollectionSource::PublicUser { username } => format!("@{username}"),
        };

        let mut title_row = row![
            text(&selected.label)
                .size(19)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_PRIMARY),
            text(source_badge).size(12).color(palette::TEXT_SECONDARY),
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        if let Some(is_public) = selected.public {
            let color = if is_public {
                palette::SUCCESS
            } else {
                palette::WARNING
            };
            title_row = title_row.push(
                container(
                    text(if is_public { "Public" } else { "Private" })
                        .size(11)
                        .font(FONT_SEMIBOLD)
                        .color(color),
                )
                .padding([2, 8])
                .style(badge_chip_style(color)),
            );
        }

        if let Some(total) = state.controller.total() {
            title_row = title_row.push(
                text(format!("{total} wallpapers"))
                    .size(12)
                    .font(FONT_MONO)
                    .color(palette::TEXT_SECONDARY),
            );
        }

        title_row = title_row.push(toolbar_pill_button(
            Id::new("collections-main-refresh"),
            Icon::Refresh,
            "Refresh",
            false,
            Some(Message::GalleryRefresh(GalleryKind::Collections)),
        ));

        let purity = state.controller.purity();
        let nsfw_label = if state.selectable_purity.nsfw {
            "NSFW"
        } else {
            "NSFW (key)"
        };
        let mut purity_row = row![
            text("Purity")
                .size(12)
                .font(FONT_MEDIUM)
                .color(palette::TEXT_SECONDARY),
            focusable_button_with_radius(
                Id::new("collections-purity-sfw"),
                button(text("SFW").size(12).font(FONT_MEDIUM))
                    .padding([5, 11])
                    .style(pill_button_style(purity.sfw)),
                Some(Message::CollectionsTogglePurity(Purity::Sfw)),
                8.0,
            ),
            focusable_button_with_radius(
                Id::new("collections-purity-sketchy"),
                button(text("Sketchy").size(12).font(FONT_MEDIUM))
                    .padding([5, 11])
                    .style(pill_button_style(purity.sketchy)),
                Some(Message::CollectionsTogglePurity(Purity::Sketchy)),
                8.0,
            ),
            focusable_button_with_radius(
                Id::new("collections-purity-nsfw"),
                button(text(nsfw_label).size(12).font(FONT_MEDIUM))
                    .padding([5, 11])
                    .style(pill_button_style(purity.nsfw)),
                Some(Message::CollectionsTogglePurity(Purity::Nsfw)),
                8.0,
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        if purity.nsfw && !state.selectable_purity.nsfw {
            purity_row = purity_row.push(
                text("Upstream enforces NSFW access for this session.")
                    .size(11)
                    .color(palette::WARNING),
            );
        }

        let header =
            container(column![title_row.wrap().vertical_spacing(6), purity_row].spacing(8))
                .padding([10, 14])
                .width(Length::Fill)
                .style(bento_card_style());

        let grid = gallery_grid::view(GalleryGridView {
            kind: GalleryKind::Collections,
            scrollable_id: state.scrollable_id,
            gallery_focus_id: state.gallery_focus_id,
            retry_focus_id: state.retry_focus_id,
            clear_filters_focus_id: None,
            metrics: state.metrics,
            items: state.controller.items(),
            status: state.controller.items_status(),
            is_loading: state.controller.is_loading_items(),
            total: state.controller.total(),
            can_load_more: state.controller.can_load_more(),
            selected: state.selected_tile,
            hovered: state.hovered,
            hover_scale: state.hover_scale,
            tile_fit_cover: state.tile_fit_cover,
            always_show_meta: state.always_show_meta,
            solid_fallback: state.solid_fallback,
            empty_message: "This collection has no wallpapers for the selected purity.",
            show_account_shortcut_on_unauthorized: state.is_guest,
            offline_cached_visible: state.offline_cached_visible,
            similarity_handoff_id: None,
            show_clear_filters: false,
            thumbnail_state: state.thumbnail_state,
        });

        return column![header, grid]
            .spacing(12)
            .width(Length::Fill)
            .height(Length::Fill)
            .into();
    }

    if let Some(reason) = state.controller.items_blocked() {
        let mut actions = row![focusable_button(
            Id::new("collections-blocked-account"),
            button(text("Open Account").size(13).font(FONT_MEDIUM))
                .padding([8, 16])
                .style(secondary_button_style()),
            Some(Message::Navigate(Route::Account)),
        )]
        .spacing(10)
        .align_y(Alignment::Center);

        if matches!(reason, OwnItemsBlockedReason::Unverified(_)) {
            let refresh_btn = focusable_button(
                Id::new("collections-blocked-verify"),
                button(
                    text(if state.refresh_busy {
                        "Verifying…"
                    } else {
                        "Refresh & verify"
                    })
                    .size(13)
                    .font(FONT_MEDIUM),
                )
                .padding([8, 16])
                .style(pill_button_style(false)),
                (!state.refresh_busy).then_some(Message::RefreshAccount { reverify: true }),
            );
            actions = actions.push(refresh_btn);
        }

        let card = container(
            column![
                text("Collection items require a verified username")
                    .size(17)
                    .font(FONT_SEMIBOLD)
                    .color(palette::WARNING),
                text(reason.explanation())
                    .size(13)
                    .color(palette::TEXT_SECONDARY),
                actions,
            ]
            .spacing(10)
            .align_x(Alignment::Start),
        )
        .padding(24)
        .width(Length::Fill)
        .max_width(520.0)
        .style(status_tint_style(palette::WARNING));

        return container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .into();
    }

    let prompt_text = if let Some(blocked) = state.controller.own_items_blocked_reason()
        && matches!(blocked, OwnItemsBlockedReason::Unverified(_))
    {
        "Your own collection list is visible on the left, while item access stays locked until your username is verified. You can still browse any other user's public collections."
    } else {
        "Select a collection on the left, or enter a Wallhaven username to browse public collections."
    };

    container(
        container(
            column![
                icon(Icon::Folder, 28.0, palette::TEXT_SECONDARY),
                text("Select a collection")
                    .size(17)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_PRIMARY),
                text(prompt_text).size(13).color(palette::TEXT_SECONDARY),
            ]
            .spacing(8),
        )
        .padding(24)
        .width(Length::Fill)
        .max_width(520.0)
        .style(bento_card_style()),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .into()
}
