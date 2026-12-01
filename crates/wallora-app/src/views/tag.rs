use iced::widget::{Id, button, column, container, row, text};
use iced::{Alignment, Color, Element, Length};
use wallora_core::domain::{Purity, PurityMask, Wallpaper};
use wallora_core::provider::ProviderError;
use wallora_core::services::{ProfileTagUnsupportedAction, TagMetadataStatus, TagPageController};

use crate::icons::{Icon, icon};
use crate::message::{GalleryKind, Message, Route};
use crate::theme::{
    FONT_MEDIUM, FONT_MONO, FONT_SEMIBOLD, badge_chip_style, bento_card_style, card_style, palette,
    pill_button_style, secondary_button_style,
};
use crate::views::{GalleryFilterBarProps, gallery_filter_bar};
use crate::widgets::apple_chrome::{handoff_disclosure_row, toolbar_pill_button};
use crate::widgets::focus::{focusable_button, focusable_button_with_radius};
use crate::widgets::gallery_grid::{self, GalleryGridView, GridMetrics};
use crate::widgets::thumbnail::ThumbnailViewState;

pub struct TagViewState<'a, F>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    pub controller: &'a TagPageController,
    pub back_label: &'a str,
    pub selectable_purity: PurityMask,
    pub is_guest: bool,
    pub offline_cached_visible: bool,
    pub scrollable_id: &'a Id,
    pub gallery_focus_id: &'a Id,
    pub retry_focus_id: &'a Id,
    pub metrics: &'a GridMetrics,
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
    pub hover_scale: f32,
    pub tile_fit_cover: bool,
    pub always_show_meta: bool,
    pub solid_fallback: bool,
    pub thumbnail_state: F,
}

fn purity_display(purity: Purity) -> (&'static str, Color) {
    match purity {
        Purity::Sfw => ("SFW", palette::SUCCESS),
        Purity::Sketchy => ("Sketchy", palette::WARNING),
        Purity::Nsfw => ("NSFW", palette::ERROR_TEXT),
    }
}

pub fn view<'a, F>(state: TagViewState<'a, F>) -> Element<'a, Message>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    let title = match state.controller.tag() {
        Some(tag) => format!("#{}", tag.name),
        None => match state.controller.hint_name() {
            Some(name) => format!("#{name}"),
            None => state
                .controller
                .tag_id()
                .map_or_else(|| "Tag".to_string(), |id| format!("Tag #{id}")),
        },
    };

    let mut top_bar = row![
        focusable_button_with_radius(
            Id::new("tag-back"),
            button(
                row![
                    icon(Icon::ChevronLeft, 13.0, palette::TEXT_PRIMARY),
                    text(state.back_label).size(12).font(FONT_MEDIUM),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([7, 12])
            .style(secondary_button_style()),
            Some(Message::TagBack),
            9.0,
        ),
        text(title)
            .size(22)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_PRIMARY),
        toolbar_pill_button(
            Id::new("tag-search-this-tag"),
            Icon::Search,
            "Search this tag",
            false,
            Some(Message::TagSearchThisTag),
        ),
        toolbar_pill_button(
            Id::new("tag-refresh"),
            Icon::Refresh,
            "Refresh",
            false,
            Some(Message::GalleryRefresh(GalleryKind::Tag)),
        ),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if let Some(total) = state.controller.total() {
        top_bar = top_bar.push(
            text(format!("{total} wallpapers"))
                .size(12)
                .font(FONT_MONO)
                .color(palette::TEXT_SECONDARY),
        );
    }

    let mut meta_col = column![].spacing(8);
    match state.controller.metadata_status() {
        TagMetadataStatus::Idle | TagMetadataStatus::Loading => {
            meta_col = meta_col.push(
                text("Loading tag metadata…")
                    .size(12)
                    .color(palette::TEXT_SECONDARY),
            );
        }
        TagMetadataStatus::Loaded(tag) => {
            let (purity_text, purity_color) = purity_display(tag.purity);
            let mut details = row![
                text(format!("Name: {}", tag.name))
                    .size(12)
                    .font(FONT_MEDIUM)
                    .color(palette::TEXT_PRIMARY),
                text(format!("Category: {}", tag.category))
                    .size(12)
                    .color(palette::TEXT_SECONDARY),
                container(
                    text(purity_text)
                        .size(11)
                        .font(FONT_SEMIBOLD)
                        .color(purity_color)
                )
                .padding([2, 8])
                .style(badge_chip_style(purity_color)),
                text(format!("Created {}", tag.created_at))
                    .size(12)
                    .font(FONT_MONO)
                    .color(palette::TEXT_SECONDARY),
            ]
            .spacing(12)
            .align_y(Alignment::Center);

            if !tag.alias.trim().is_empty() {
                details = details.push(
                    text(format!("Alias: {}", tag.alias))
                        .size(12)
                        .color(palette::TEXT_SECONDARY),
                );
            }
            meta_col = meta_col.push(details.wrap().vertical_spacing(6));
        }
        TagMetadataStatus::Failed(err) => {
            let mut actions = row![focusable_button(
                Id::new("tag-retry-metadata"),
                button(text("Retry metadata").size(12).font(FONT_MEDIUM))
                    .padding([5, 12])
                    .style(pill_button_style(false)),
                Some(Message::TagRetryMetadata),
            )]
            .spacing(8)
            .align_y(Alignment::Center);

            if state.is_guest && *err == ProviderError::Unauthorized {
                actions = actions.push(focusable_button(
                    Id::new("tag-metadata-open-account"),
                    button(text("Open Account").size(12).font(FONT_MEDIUM))
                        .padding([5, 12])
                        .style(pill_button_style(false)),
                    Some(Message::Navigate(Route::Account)),
                ));
            }

            meta_col = meta_col.push(
                column![
                    text(format!(
                        "Could not load tag metadata: {}",
                        err.user_message()
                    ))
                    .size(12)
                    .color(palette::ERROR_TEXT),
                    actions,
                ]
                .spacing(6),
            );
        }
    }

    meta_col = meta_col.push(handoff_disclosure_row(
        Id::new("tag-directory-handoff"),
        ProfileTagUnsupportedAction::TagDirectory.title(),
        ProfileTagUnsupportedAction::TagDirectory.explanation(),
        ProfileTagUnsupportedAction::TagDirectory.label(),
        Message::TagOpenDirectoryHandOff,
    ));

    let meta_failed = matches!(
        state.controller.metadata_status(),
        TagMetadataStatus::Failed(_)
    );
    let meta_card = container(meta_col)
        .padding([10, 14])
        .width(Length::Fill)
        .style(move |t| {
            if meta_failed {
                card_style(palette::ERROR_TEXT, 1.0)(t)
            } else {
                bento_card_style()(t)
            }
        });

    let filter_bar = gallery_filter_bar(GalleryFilterBarProps {
        prefix: "tag",
        purity: state.controller.purity(),
        selectable_purity: state.selectable_purity,
        sorting: state.controller.sorting(),
        order: state.controller.order(),
        top_range: state.controller.top_range(),
        on_toggle_purity: Message::TagTogglePurity,
        on_select_sorting: Message::TagSelectSorting,
        on_select_order: Message::TagSelectOrder,
        on_select_top_range: Message::TagSelectTopRange,
    });

    let grid = gallery_grid::view(GalleryGridView {
        kind: GalleryKind::Tag,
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
        selected: state.selected,
        hovered: state.hovered,
        hover_scale: state.hover_scale,
        tile_fit_cover: state.tile_fit_cover,
        always_show_meta: state.always_show_meta,
        solid_fallback: state.solid_fallback,
        empty_message: "No wallpapers found for this tag and purity.",
        show_account_shortcut_on_unauthorized: state.is_guest,
        offline_cached_visible: state.offline_cached_visible,
        similarity_handoff_id: None,
        show_clear_filters: false,
        thumbnail_state: state.thumbnail_state,
    });

    column![
        top_bar.wrap().vertical_spacing(8),
        meta_card,
        filter_bar,
        grid,
    ]
    .spacing(12)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
