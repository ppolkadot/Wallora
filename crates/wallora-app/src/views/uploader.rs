use iced::widget::{Id, button, column, container, row, text};
use iced::{Alignment, Element, Length};
use wallora_core::domain::{PurityMask, Wallpaper};
use wallora_core::services::{ProfileTagUnsupportedAction, UploaderController};

use crate::icons::{Icon, icon};
use crate::message::{GalleryKind, Message};
use crate::theme::{
    FONT_MEDIUM, FONT_MONO, FONT_SEMIBOLD, bento_card_style, palette, pill_button_style,
    secondary_button_style,
};
use crate::views::{GalleryFilterBarProps, gallery_filter_bar};
use crate::widgets::apple_chrome::{handoff_disclosure_row, toolbar_pill_button};
use crate::widgets::focus::focusable_button_with_radius;
use crate::widgets::gallery_grid::{self, GalleryGridView, GridMetrics};
use crate::widgets::thumbnail::ThumbnailViewState;

pub struct UploaderViewState<'a, F>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    pub controller: &'a UploaderController,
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

pub fn view<'a, F>(state: UploaderViewState<'a, F>) -> Element<'a, Message>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    let username = state.controller.username().unwrap_or("uploader");
    let title = format!("@{username}");
    let search_label = format!("Search @{username}");

    let mut top_bar = row![
        focusable_button_with_radius(
            Id::new("uploader-back"),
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
            Some(Message::UploaderBack),
            9.0,
        ),
        text(title)
            .size(22)
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_PRIMARY),
        toolbar_pill_button(
            Id::new("uploader-view-public-collections"),
            Icon::Folder,
            "View public collections",
            false,
            Some(Message::UploaderViewPublicCollections),
        ),
        focusable_button_with_radius(
            Id::new("uploader-search-uploads"),
            button(
                row![
                    icon(Icon::Search, 13.0, palette::TEXT_PRIMARY),
                    text(search_label).size(12).font(FONT_MEDIUM),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([6, 11])
            .style(pill_button_style(false)),
            Some(Message::UploaderSearchUploads),
            9.0,
        ),
        toolbar_pill_button(
            Id::new("uploader-refresh"),
            Icon::Refresh,
            "Refresh",
            false,
            Some(Message::GalleryRefresh(GalleryKind::Uploader)),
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

    let profile_handoff_card = container(handoff_disclosure_row(
        Id::new("uploader-profile-handoff"),
        ProfileTagUnsupportedAction::UserProfileAndComments.title(),
        ProfileTagUnsupportedAction::UserProfileAndComments.explanation(),
        ProfileTagUnsupportedAction::UserProfileAndComments.label(),
        Message::UploaderOpenProfileHandOff,
    ))
    .padding(2)
    .width(Length::Fill)
    .style(bento_card_style());

    let filter_bar = gallery_filter_bar(GalleryFilterBarProps {
        prefix: "uploader",
        purity: state.controller.purity(),
        selectable_purity: state.selectable_purity,
        sorting: state.controller.sorting(),
        order: state.controller.order(),
        top_range: state.controller.top_range(),
        on_toggle_purity: Message::UploaderTogglePurity,
        on_select_sorting: Message::UploaderSelectSorting,
        on_select_order: Message::UploaderSelectOrder,
        on_select_top_range: Message::UploaderSelectTopRange,
    });

    let grid = gallery_grid::view(GalleryGridView {
        kind: GalleryKind::Uploader,
        scrollable_id: state.scrollable_id,
        gallery_focus_id: state.gallery_focus_id,
        retry_focus_id: state.retry_focus_id,
        clear_filters_focus_id: None,
        metrics: state.metrics,
        items: state.controller.items(),
        status: state.controller.status(),
        is_loading: state.controller.is_loading(),
        total: state.controller.total(),
        can_load_more: state.controller.can_load_more(),
        selected: state.selected,
        hovered: state.hovered,
        hover_scale: state.hover_scale,
        tile_fit_cover: state.tile_fit_cover,
        always_show_meta: state.always_show_meta,
        solid_fallback: state.solid_fallback,
        empty_message: "No wallpapers found for this uploader and purity.",
        show_account_shortcut_on_unauthorized: state.is_guest,
        offline_cached_visible: state.offline_cached_visible,
        similarity_handoff_id: None,
        show_clear_filters: false,
        thumbnail_state: state.thumbnail_state,
    });

    column![
        top_bar.wrap().vertical_spacing(8),
        profile_handoff_card,
        filter_bar,
        grid,
    ]
    .spacing(12)
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
