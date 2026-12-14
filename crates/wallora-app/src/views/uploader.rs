use iced::widget::{Id, Space, button, column, container, row, text};
use iced::{Alignment, Element, Length};
use wallora_core::domain::{PurityMask, Wallpaper};
use wallora_core::services::{ProfileTagUnsupportedAction, UploaderController};

use crate::icons::{Icon, icon};
use crate::message::{GalleryKind, Message};
use crate::theme::{FONT_SEMIBOLD, ghost_icon_button_style, palette};
use crate::views::{
    GalleryFilterBarProps, NARROW_TOOLBAR_WIDTH, compact_options_drawer, compact_options_toggle,
    gallery_filter_bar,
};
use crate::widgets::apple_chrome::{
    handoff_disclosure_row, toolbar_icon_button, toolbar_pill_button,
};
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
    pub compact_height: bool,
    pub compact_options_open: bool,
    /// Tallest the folded options drawer may grow (see `views::compact_drawer_max`).
    pub options_drawer_max: f32,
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

fn website_profile<'a>() -> Element<'a, Message> {
    handoff_disclosure_row(
        Id::new("uploader-profile-handoff"),
        ProfileTagUnsupportedAction::UserProfileAndComments.title(),
        "Profile details and comments are available on Wallhaven.",
        ProfileTagUnsupportedAction::UserProfileAndComments.label(),
        Message::UploaderOpenProfileHandOff,
    )
}

pub fn view<'a, F>(state: UploaderViewState<'a, F>) -> Element<'a, Message>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    let title = state
        .controller
        .username()
        .map_or_else(|| "Uploader".to_owned(), |name| format!("@{name}"));
    let heading = text(title)
        .font(FONT_SEMIBOLD)
        .color(palette::TEXT_PRIMARY)
        .size(if state.compact_height { 19 } else { 27 });
    let identity: Element<'a, Message> = if state.compact_height {
        heading.into()
    } else {
        let byline = state.controller.total().map_or_else(
            || "Uploaded wallpapers".to_owned(),
            |total| {
                format!(
                    "{total} uploaded wallpaper{}",
                    if total == 1 { "" } else { "s" }
                )
            },
        );
        column![
            heading,
            text(byline)
                .size(12)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_SECONDARY)
        ]
        .spacing(2)
        .into()
    };

    // Short narrow windows keep every toolbar action on one row: secondary actions shrink to
    // icons (their tooltips carry the labels) instead of wrapping the bar onto a second row.
    let icon_only_actions =
        state.compact_height && state.metrics.window_width < NARROW_TOOLBAR_WIDTH;

    let mut top_bar = row![
        focusable_button_with_radius(
            Id::new("uploader-back"),
            button(
                row![
                    icon(Icon::ChevronLeft, 13.0, palette::TEXT_PRIMARY),
                    text(state.back_label).size(12).font(FONT_SEMIBOLD),
                ]
                .spacing(5)
                .align_y(Alignment::Center),
            )
            .padding([7, 12])
            .style(ghost_icon_button_style(false)),
            Some(Message::UploaderBack),
            9.0,
        ),
        identity,
        if icon_only_actions {
            toolbar_icon_button(
                Id::new("uploader-view-public-collections"),
                Icon::Folder,
                "View public collections",
                false,
                Some(Message::UploaderViewPublicCollections),
            )
        } else {
            toolbar_pill_button(
                Id::new("uploader-view-public-collections"),
                Icon::Folder,
                "View public collections",
                false,
                Some(Message::UploaderViewPublicCollections),
            )
        },
        if icon_only_actions {
            toolbar_icon_button(
                Id::new("uploader-search-uploads"),
                Icon::Search,
                "Search uploads",
                false,
                Some(Message::UploaderSearchUploads),
            )
        } else {
            toolbar_pill_button(
                Id::new("uploader-search-uploads"),
                Icon::Search,
                "Search uploads",
                false,
                Some(Message::UploaderSearchUploads),
            )
        },
        if state.compact_height {
            toolbar_icon_button(
                Id::new("uploader-refresh"),
                Icon::Refresh,
                "Refresh",
                false,
                Some(Message::GalleryRefresh(GalleryKind::Uploader)),
            )
        } else {
            toolbar_pill_button(
                Id::new("uploader-refresh"),
                Icon::Refresh,
                "Refresh",
                false,
                Some(Message::GalleryRefresh(GalleryKind::Uploader)),
            )
        },
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    if state.compact_height {
        top_bar = top_bar.push(compact_options_toggle(state.compact_options_open));
    }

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

    // Both layouts keep the same slots (bar, options, grid) so the gallery's scroll and focus
    // survive a resize between them. Short windows fold the secondary cards behind a disclosure.
    let options: Element<'a, Message> = if state.compact_height {
        if state.compact_options_open {
            compact_options_drawer(
                column![website_profile(), filter_bar].spacing(8),
                state.options_drawer_max,
            )
        } else {
            Space::new().height(Length::Shrink).into()
        }
    } else {
        filter_bar
    };

    let site_link: Element<'a, Message> = if state.compact_height {
        Space::new().height(Length::Shrink).into()
    } else {
        container(website_profile())
            .padding([4, 0])
            .width(Length::Fill)
            .into()
    };

    let reading_tint = || crate::theme::reading_tint_style(!state.solid_fallback);
    let top_bar =
        container(
            top_bar
                .wrap()
                .vertical_spacing(if state.compact_height { 6 } else { 8 }),
        )
        .width(Length::Fill)
        .style(reading_tint());
    let options = container(options).style(reading_tint());
    let site_link = container(site_link).style(reading_tint());
    column![
        top_bar,
        options,
        column![grid, site_link].height(Length::Fill)
    ]
    .spacing(if state.compact_height { 6 } else { 12 })
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}
