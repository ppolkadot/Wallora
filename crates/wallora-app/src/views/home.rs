use iced::widget::{Id, Space, container, row, rule, scrollable, text};
use iced::{Alignment, Element, Length, widget::column};
use wallora_core::domain::{TopRange, Wallpaper};
use wallora_core::services::{
    DiscoveryController, DiscoveryView, SiteGapAction, UnsupportedFeature,
};

use crate::icons::Icon;
use crate::message::{GalleryKind, Message};
use crate::theme::{FONT_SEMIBOLD, glass, palette, slim_scrollable_style, subtle_rule_style};
use crate::views::top_range_label;
use crate::widgets::apple_chrome::{
    SegmentedItem, handoff_disclosure_row, segmented_control, toolbar_icon_button,
    toolbar_pill_button,
};
use crate::widgets::gallery_grid::{self, GalleryGridView, GridMetrics};
use crate::widgets::glass_shader::{GlassCtx, glass_panel};
use crate::widgets::thumbnail::ThumbnailViewState;

/// Maximum height of the expanded "Feed links" links drawer before it scrolls internally.
pub const HOME_LINKS_DRAWER_MAX: f32 = 200.0;
/// Short windows get a smaller drawer so the gallery keeps a usable viewport.
pub const HOME_LINKS_DRAWER_MAX_COMPACT: f32 = 72.0;
/// Chrome around the compact links drawer: card padding plus the gaps above and below it.
pub const LINKS_DRAWER_CHROME: f32 = 20.0;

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
    pub glass: GlassCtx,
    pub is_guest: bool,
    pub offline_cached_visible: bool,
    pub site_gaps_expanded: bool,
    pub compact_height: bool,
    pub compact_width: bool,
    /// Tallest the compact links drawer may grow (see `views::compact_drawer_max`).
    pub compact_links_drawer_max: f32,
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

    let compact = state.compact_width || state.compact_height;
    // A source and a scope, not a splash header. The unpainted content area is reserved for photos.
    let feed_tabs = segmented_control(
        vec![
            SegmentedItem {
                id: Id::new("home-tab-latest"),
                label: "Latest",
                icon: None,
                active: is_latest,
                message: Message::HomeSelectLatest,
            },
            SegmentedItem {
                id: Id::new("home-tab-toplist"),
                label: "Toplist",
                icon: None,
                active: is_toplist,
                message: Message::HomeSelectToplist,
            },
            SegmentedItem {
                id: Id::new("home-tab-random"),
                label: "Random",
                icon: None,
                active: is_random,
                message: Message::HomeSelectRandom,
            },
        ],
        compact,
    );
    let roomy = !state.compact_height && state.metrics.avail_width >= 630.0;
    let refresh_btn = toolbar_icon_button(
        Id::new("home-refresh"),
        if is_random {
            Icon::Shuffle
        } else {
            Icon::Refresh
        },
        if is_random {
            "Shuffle wallpapers"
        } else {
            "Refresh feed"
        },
        false,
        Some(Message::GalleryRefresh(GalleryKind::Home)),
    );
    let gaps_toggle = toolbar_pill_button(
        Id::new("home-site-gaps-toggle"),
        Icon::ExternalLink,
        if state.site_gaps_expanded {
            "Hide feed links"
        } else {
            "Feed links"
        },
        state.site_gaps_expanded,
        Some(Message::HomeToggleSiteGaps),
    );
    let rail: Element<'a, Message> = if roomy {
        row![
            text("Browse")
                .size(23)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_PRIMARY),
            Space::new().width(Length::Fill),
            feed_tabs,
            refresh_btn,
            gaps_toggle
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
    } else {
        row![feed_tabs, refresh_btn, gaps_toggle]
            .spacing(5)
            .align_y(Alignment::Center)
            .wrap()
            .vertical_spacing(4)
            .into()
    };
    let mut header = column![rail].spacing(if roomy { 8 } else { 4 });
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
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_SECONDARY),
            segmented_control(range_items, true),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(6);
        header = header.push(range_row);
    }

    if roomy {
        header = header.push(rule::horizontal(1).style(subtle_rule_style()));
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
        empty_message: "No wallpapers in this feed",
        show_account_shortcut_on_unauthorized: state.is_guest,
        offline_cached_visible: state.offline_cached_visible,
        similarity_handoff_id: None,
        show_clear_filters: false,
        thumbnail_state: state.thumbnail_state,
    });

    let header = container(header)
        .width(Length::Fill)
        .style(crate::theme::reading_tint_style(!state.solid_fallback));
    let mut page = column![header, grid]
        .spacing(if state.compact_height { 8 } else { 12 })
        .width(Length::Fill)
        .height(Length::Fill);

    // Only an open drawer uses a second material plane; keep the whole grid free when closed.
    if state.site_gaps_expanded {
        let card_width = (state.metrics.avail_width - 32.0).clamp(160.0, 320.0);
        let hot_handoff = UnsupportedFeature::HotSorting.hand_off();
        let mut cards = row![
            container(handoff_disclosure_row(
                Id::new("home-site-gap-hot"),
                UnsupportedFeature::HotSorting.title(),
                UnsupportedFeature::HotSorting.explanation(),
                hot_handoff.label,
                Message::OpenUnsupportedFeature(UnsupportedFeature::HotSorting),
            ))
            .width(Length::Fixed(card_width))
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
                .width(Length::Fixed(card_width)),
            );
        }

        // Bounded drawer: the links scroll inside a capped height so expanding them can never
        // squeeze the gallery viewport away (it previously shrank to ~0 px on short windows).
        let drawer_max = if state.compact_height {
            state.compact_links_drawer_max
        } else {
            HOME_LINKS_DRAWER_MAX
        };
        let drawer = crate::widgets::scroll_chain::smooth(
            scrollable(cards.wrap().vertical_spacing(8))
                .style(slim_scrollable_style())
                .height(Length::Shrink),
        );
        let panel = glass_panel(
            container(container(drawer).max_height(drawer_max))
                .padding([6, 10])
                .width(Length::Fill),
            state.glass,
        )
        .radius(glass::RADIUS_CARD)
        .large(false)
        .shadows(glass::SHADOW_CARD);
        page = page.push(panel);
    }
    page.into()
}
