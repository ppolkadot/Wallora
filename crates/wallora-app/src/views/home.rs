use iced::widget::{Id, container, row, scrollable, text};
use iced::{Alignment, Element, Length, widget::column};
use wallora_core::domain::{TopRange, Wallpaper};
use wallora_core::services::{
    DiscoveryController, DiscoveryView, SiteGapAction, UnsupportedFeature,
};

use crate::icons::Icon;
use crate::message::{GalleryKind, Message};
use crate::theme::{
    FONT_MEDIUM, FONT_MONO, FONT_SEMIBOLD, bento_card_style, palette, slim_scrollable_style,
};
use crate::views::top_range_label;
use crate::widgets::apple_chrome::{
    SegmentedItem, handoff_disclosure_row, segmented_control, toolbar_pill_button,
};
use crate::widgets::gallery_grid::{self, GalleryGridView, GridMetrics};
use crate::widgets::thumbnail::ThumbnailViewState;

/// Maximum height of the expanded "On Wallhaven" links drawer before it scrolls internally.
pub const HOME_LINKS_DRAWER_MAX: f32 = 200.0;
/// Short windows get a smaller drawer so the gallery keeps a usable viewport.
pub const HOME_LINKS_DRAWER_MAX_COMPACT: f32 = 72.0;

pub const ALL_TOP_RANGES: [TopRange; 7] = [
    TopRange::OneDay,
    TopRange::ThreeDays,
    TopRange::OneWeek,
    TopRange::OneMonth,
    TopRange::ThreeMonths,
    TopRange::SixMonths,
    TopRange::OneYear,
];

pub struct HomeViewState<'a, F>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    pub controller: &'a DiscoveryController,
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
    pub is_guest: bool,
    pub offline_cached_visible: bool,
    pub site_gaps_expanded: bool,
    pub compact_height: bool,
    pub compact_width: bool,
    pub thumbnail_state: F,
}

pub fn view<'a, F>(state: HomeViewState<'a, F>) -> Element<'a, Message>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    let active_view = state.controller.view();
    let is_latest = matches!(active_view, DiscoveryView::Latest);
    let is_toplist = matches!(active_view, DiscoveryView::Toplist { .. });
    let is_random = matches!(active_view, DiscoveryView::Random);

    let feed_tabs = segmented_control(
        vec![
            SegmentedItem {
                id: Id::new("home-tab-latest"),
                label: "Latest",
                icon: Some(Icon::Sparkles),
                active: is_latest,
                message: Message::HomeSelectLatest,
            },
            SegmentedItem {
                id: Id::new("home-tab-toplist"),
                label: "Toplist",
                icon: Some(Icon::Flame),
                active: is_toplist,
                message: Message::HomeSelectToplist,
            },
            SegmentedItem {
                id: Id::new("home-tab-random"),
                label: "Random",
                icon: Some(Icon::Shuffle),
                active: is_random,
                message: Message::HomeSelectRandom,
            },
        ],
        state.compact_width || state.compact_height,
    );

    let refresh_label = if is_random { "New Random" } else { "Refresh" };
    let refresh_btn = toolbar_pill_button(
        Id::new("home-refresh"),
        Icon::Refresh,
        refresh_label,
        false,
        Some(Message::GalleryRefresh(GalleryKind::Home)),
    );

    let mut title_row = row![
        text("Browse")
            .size(if state.compact_height { 19 } else { 22 })
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_PRIMARY),
        feed_tabs,
        refresh_btn,
    ]
    .spacing(if state.compact_width { 8 } else { 12 })
    .align_y(Alignment::Center);

    if let Some(total) = state.controller.total() {
        title_row = title_row.push(
            text(format!("{total} results"))
                .size(12)
                .font(FONT_MONO)
                .color(palette::TEXT_SECONDARY),
        );
    }

    let mut header = column![title_row.wrap().vertical_spacing(6)].spacing(8);

    if let DiscoveryView::Toplist { range } = active_view {
        let range_items: Vec<SegmentedItem<'_, Message>> = ALL_TOP_RANGES
            .into_iter()
            .map(|option| SegmentedItem {
                id: Id::from(format!("home-range-{}", option.as_param())),
                label: top_range_label(option),
                icon: None,
                active: option == range,
                message: Message::HomeSelectTopRange(option),
            })
            .collect();
        let range_row = row![
            text("Range")
                .size(12)
                .font(FONT_MEDIUM)
                .color(palette::TEXT_SECONDARY),
            segmented_control(range_items, true),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(6);
        header = header.push(range_row);
    }

    let grid = gallery_grid::view(GalleryGridView {
        kind: GalleryKind::Home,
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
        empty_message: "No wallpapers returned for this feed.",
        show_account_shortcut_on_unauthorized: state.is_guest,
        offline_cached_visible: state.offline_cached_visible,
        similarity_handoff_id: None,
        show_clear_filters: false,
        thumbnail_state: state.thumbnail_state,
    });

    let toggle_label = if state.site_gaps_expanded {
        "Hide links"
    } else {
        "On Wallhaven"
    };
    let mut gaps_col = column![
        row![
            text("Official API scope — extra web tools open on wallhaven.cc")
                .size(12)
                .color(palette::TEXT_SECONDARY)
                .width(Length::Fill),
            toolbar_pill_button(
                Id::new("home-site-gaps-toggle"),
                Icon::ExternalLink,
                toggle_label,
                state.site_gaps_expanded,
                Some(Message::HomeToggleSiteGaps),
            ),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    ]
    .spacing(8);

    if state.site_gaps_expanded {
        let hot_handoff = UnsupportedFeature::HotSorting.hand_off();
        let mut cards = row![
            container(handoff_disclosure_row(
                Id::new("home-site-gap-hot"),
                UnsupportedFeature::HotSorting.title(),
                UnsupportedFeature::HotSorting.explanation(),
                hot_handoff.label,
                Message::OpenUnsupportedFeature(UnsupportedFeature::HotSorting),
            ))
            .width(Length::Fixed(320.0))
        ]
        .spacing(10);

        for action in SiteGapAction::ALL {
            cards = cards.push(
                container(handoff_disclosure_row(
                    Id::from(format!("home-site-gap-{action:?}")),
                    action.title(),
                    action.explanation(),
                    action.label(),
                    Message::OpenSiteGap(action),
                ))
                .width(Length::Fixed(320.0)),
            );
        }

        // Bounded drawer: the links scroll inside a capped height so expanding them can never
        // squeeze the gallery viewport away (it previously shrank to ~0 px on short windows).
        let drawer_max = if state.compact_height {
            HOME_LINKS_DRAWER_MAX_COMPACT
        } else {
            HOME_LINKS_DRAWER_MAX
        };
        gaps_col = gaps_col.push(
            container(
                scrollable(cards.wrap().vertical_spacing(8))
                    .style(slim_scrollable_style())
                    .height(Length::Shrink),
            )
            .max_height(drawer_max),
        );
    }

    let gaps_card = container(gaps_col)
        .padding([
            if state.compact_height { 6 } else { 8 },
            if state.compact_width { 10 } else { 14 },
        ])
        .width(Length::Fill)
        .style(bento_card_style());

    column![header, grid, gaps_card]
        .spacing(if state.compact_height { 8 } else { 12 })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
