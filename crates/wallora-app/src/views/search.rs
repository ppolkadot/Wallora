use iced::widget::{Id, button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Border, Color, Element, Length};
use wallora_core::domain::{
    AspectRatio, Category, Dimensions, Purity, PurityMask, SortOrder, Sorting, TopRange, Wallpaper,
    WallpaperId,
};
use wallora_core::services::{DiscoveryController, DiscoveryFilters, UnsupportedFeature};

use crate::icons::{Icon, icon};
use crate::message::{GalleryKind, Message};
use crate::theme::{
    FONT_MEDIUM, FONT_MONO, FONT_SEMIBOLD, bento_card_style, floating_sheet_style, input_style,
    palette, pill_button_style, primary_button_style, secondary_button_style,
    slim_scrollable_style,
};
use crate::views::home::ALL_TOP_RANGES;
use crate::views::top_range_label;
use crate::widgets::apple_chrome::{
    SegmentedItem, handoff_disclosure_row, segmented_control, toolbar_pill_button,
};
use crate::widgets::aurora_shader::parse_hex_color;
use crate::widgets::focus::{FocusRing, focusable_button_with_radius};
use crate::widgets::gallery_grid::{self, GalleryGridView, GridMetrics};
use crate::widgets::thumbnail::ThumbnailViewState;

pub const ALL_SORTINGS: [Sorting; 6] = [
    Sorting::DateAdded,
    Sorting::Relevance,
    Sorting::Random,
    Sorting::Views,
    Sorting::Favorites,
    Sorting::Toplist,
];

const RESOLUTION_PRESETS: [(&str, &str); 5] = [
    ("8K", "7680x4320"),
    ("4K", "3840x2160"),
    ("21:9 UW", "3440x1440"),
    ("QHD", "2560x1440"),
    ("1080p", "1920x1080"),
];

const RATIO_PRESETS: [(&str, &str); 5] = [
    ("16:9", "16x9"),
    ("16:10", "16x10"),
    ("21:9", "21x9"),
    ("32:9", "32x9"),
    ("9:16", "9x16"),
];

const WALLHAVEN_COLOR_SWATCHES: [&str; 29] = [
    "660000", "990000", "cc0000", "cc3333", "ea4c88", "993399", "663399", "333399", "0066cc",
    "0099cc", "66cccc", "77cc33", "669900", "336600", "666600", "999900", "cccc33", "ffff00",
    "ffcc33", "ff9900", "ff6600", "cc6633", "996633", "663300", "000000", "999999", "cccccc",
    "ffffff", "424153",
];

#[derive(Debug, Clone)]
pub struct SearchInputIds {
    pub query: Id,
    pub atleast: Id,
    pub resolutions: Id,
    pub ratios: Id,
    pub colors: Id,
}

impl Default for SearchInputIds {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchInputIds {
    pub fn new() -> Self {
        Self {
            query: Id::unique(),
            atleast: Id::unique(),
            resolutions: Id::unique(),
            ratios: Id::unique(),
            colors: Id::unique(),
        }
    }
}

pub fn parse_atleast_input(raw: &str) -> Result<Option<Dimensions>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    Dimensions::parse_wxh(trimmed)
        .map(Some)
        .ok_or_else(|| "At least resolution must look like 1920x1080.".to_string())
}

pub fn parse_resolutions_input(raw: &str) -> Result<Vec<Dimensions>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut parsed = Vec::new();
    for segment in trimmed.split(',') {
        let segment = segment.trim();
        let dims = Dimensions::parse_wxh(segment).ok_or_else(|| {
            "Resolutions must be comma-separated WxH values, e.g. 1920x1080,2560x1440.".to_string()
        })?;
        parsed.push(dims);
    }
    Ok(parsed)
}

pub fn parse_ratios_input(raw: &str) -> Result<Vec<AspectRatio>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut parsed = Vec::new();
    for segment in trimmed.split(',') {
        let segment = segment.trim();
        if segment.eq_ignore_ascii_case("landscape") {
            parsed.push(AspectRatio::new("landscape"));
        } else if segment.eq_ignore_ascii_case("portrait") {
            parsed.push(AspectRatio::new("portrait"));
        } else if let Some(dims) = Dimensions::parse_wxh(segment) {
            parsed.push(AspectRatio::new(dims.to_string()));
        } else {
            return Err(
                "Ratios must be comma-separated WxH ratios (e.g. 16x9,21x9), landscape, or portrait."
                    .to_string(),
            );
        }
    }
    Ok(parsed)
}

pub fn parse_color_input(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(Some(hex.to_ascii_lowercase()))
    } else {
        Err("Color must be a 6-digit hex code like 336699 or #336699.".to_string())
    }
}

pub fn format_resolutions(resolutions: &[Dimensions]) -> String {
    resolutions
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn format_ratios(ratios: &[AspectRatio]) -> String {
    ratios
        .iter()
        .map(AspectRatio::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

pub(crate) fn sorting_label(sorting: Sorting) -> &'static str {
    match sorting {
        Sorting::DateAdded => "Date added",
        Sorting::Relevance => "Relevance",
        Sorting::Random => "Random",
        Sorting::Views => "Views",
        Sorting::Favorites => "Favorites",
        Sorting::Toplist => "Toplist",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchFiltersDraft {
    pub filters: DiscoveryFilters,
    pub atleast_input: String,
    pub resolutions_input: String,
    pub ratios_input: String,
    pub colors_input: String,
    pub error: Option<String>,
}

impl SearchFiltersDraft {
    pub fn from_applied(
        applied: &DiscoveryFilters,
        atleast_input: &str,
        resolutions_input: &str,
        ratios_input: &str,
        colors_input: &str,
    ) -> Self {
        let atleast_input = if parse_atleast_input(atleast_input).ok().flatten() == applied.atleast
        {
            atleast_input.to_string()
        } else {
            applied
                .atleast
                .map_or_else(String::new, |dims| dims.to_string())
        };
        let resolutions_input = if parse_resolutions_input(resolutions_input).ok().as_deref()
            == Some(applied.resolutions.as_slice())
        {
            resolutions_input.to_string()
        } else {
            format_resolutions(&applied.resolutions)
        };
        let ratios_input = if parse_ratios_input(ratios_input).ok().as_deref()
            == Some(applied.ratios.as_slice())
        {
            ratios_input.to_string()
        } else {
            format_ratios(&applied.ratios)
        };
        let colors_input = if parse_color_input(colors_input).ok().flatten() == applied.colors {
            colors_input.to_string()
        } else {
            applied.colors.clone().unwrap_or_default()
        };
        Self {
            filters: applied.clone(),
            atleast_input,
            resolutions_input,
            ratios_input,
            colors_input,
            error: None,
        }
    }

    pub fn has_pending_changes(&self, applied: &DiscoveryFilters) -> bool {
        if &self.filters != applied || self.error.is_some() {
            return true;
        }
        parse_atleast_input(&self.atleast_input).ok().flatten() != applied.atleast
            || parse_resolutions_input(&self.resolutions_input)
                .ok()
                .as_deref()
                != Some(applied.resolutions.as_slice())
            || parse_ratios_input(&self.ratios_input).ok().as_deref()
                != Some(applied.ratios.as_slice())
            || parse_color_input(&self.colors_input).ok().flatten() != applied.colors
    }
}

pub struct SearchViewState<'a, F>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    pub query_input: &'a str,
    pub filters_expanded: bool,
    pub filters_button_id: &'a Id,
    pub search_button_id: &'a Id,
    pub clear_button_id: &'a Id,
    pub input_ids: &'a SearchInputIds,
    pub is_guest: bool,
    pub offline_cached_visible: bool,
    pub compact_width: bool,
    pub compact_height: bool,
    pub similarity_handoff_id: Option<&'a WallpaperId>,
    pub controller: &'a DiscoveryController,
    pub scrollable_id: &'a Id,
    pub gallery_focus_id: &'a Id,
    pub retry_focus_id: &'a Id,
    pub clear_filters_focus_id: &'a Id,
    pub metrics: &'a GridMetrics,
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
    pub hover_scale: f32,
    pub tile_fit_cover: bool,
    pub always_show_meta: bool,
    pub solid_fallback: bool,
    pub thumbnail_state: F,
}

fn active_advanced_filter_count(filters: &wallora_core::services::DiscoveryFilters) -> usize {
    let mut count = 0;
    if filters.atleast.is_some() {
        count += 1;
    }
    if !filters.resolutions.is_empty() {
        count += 1;
    }
    if !filters.ratios.is_empty() {
        count += 1;
    }
    if filters.colors.is_some() {
        count += 1;
    }
    if filters.sorting == Some(Sorting::Toplist) && filters.top_range.is_some() {
        count += 1;
    }
    count
}

fn active_filter_chip<'a>(
    id: Id,
    label: String,
    swatch_hex: Option<&str>,
    on_remove: Message,
) -> Element<'a, Message> {
    let mut inner = row![].spacing(6).align_y(Alignment::Center);
    if let Some(hex) = swatch_hex
        && let Some(c) = parse_hex_color(hex)
    {
        inner = inner.push(
            container(iced::widget::Space::new().width(10).height(10)).style(move |_| {
                container::Style {
                    background: Some(c.into()),
                    border: Border {
                        color: Color::from_rgba(1.0, 1.0, 1.0, 0.35),
                        width: 1.0,
                        radius: 999.0.into(),
                    },
                    ..Default::default()
                }
            }),
        );
    }
    inner = inner
        .push(text(label).size(12).font(FONT_MEDIUM))
        .push(icon(Icon::Close, 10.0, palette::TEXT_SECONDARY));

    focusable_button_with_radius(
        id,
        button(inner).padding([5, 9]).style(pill_button_style(true)),
        Some(on_remove),
        999.0,
    )
}

pub fn view<'a, F>(state: SearchViewState<'a, F>) -> Element<'a, Message>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    let filters = state.controller.filters();
    let adv_count = active_advanced_filter_count(filters);
    let filters_label = if state.filters_expanded {
        "Close filters".to_string()
    } else if adv_count > 0 {
        format!("Filters ({adv_count})")
    } else {
        "Filters".to_string()
    };

    let query_box = container(
        row![
            icon(Icon::Search, 14.0, palette::TEXT_SECONDARY),
            FocusRing::observe_child(
                text_input(
                    "Search tags, -exclude, +require, @user, id:N, type:png, like:ID",
                    state.query_input,
                )
                .id(state.input_ids.query.clone())
                .on_input(Message::SearchQueryChanged)
                .on_submit(Message::SearchSubmit)
                .style(input_style())
                .padding([7, 10])
                .width(Length::Fill),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill);

    let mut search_bar = row![
        text("Search")
            .size(if state.compact_height { 19 } else { 22 })
            .font(FONT_SEMIBOLD)
            .color(palette::TEXT_PRIMARY),
        query_box,
        FocusRing::new(
            state.search_button_id.clone(),
            button(text("Search").size(13).font(FONT_SEMIBOLD))
                .padding([8, 16])
                .on_press(Message::SearchSubmit)
                .style(primary_button_style()),
        )
        .on_activate(Message::SearchSubmit),
        FocusRing::new(
            state.clear_button_id.clone(),
            button(text("Clear").size(13).font(FONT_MEDIUM))
                .padding([8, 14])
                .on_press(Message::SearchClear)
                .style(secondary_button_style()),
        )
        .on_activate(Message::SearchClear),
        FocusRing::new(
            state.filters_button_id.clone(),
            button(
                row![
                    icon(Icon::Sliders, 13.0, palette::TEXT_PRIMARY),
                    text(filters_label).size(13).font(FONT_MEDIUM),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([8, 14])
            .on_press(Message::SearchToggleFiltersPanel)
            .style(pill_button_style(state.filters_expanded || adv_count > 0)),
        )
        .on_activate(Message::SearchToggleFiltersPanel),
    ]
    .spacing(if state.compact_width { 8 } else { 10 })
    .align_y(Alignment::Center);

    if filters.sorting == Some(Sorting::Random) {
        search_bar = search_bar.push(toolbar_pill_button(
            Id::new("search-new-random"),
            Icon::Shuffle,
            "New Random",
            false,
            Some(Message::GalleryRefresh(GalleryKind::Search)),
        ));
    }

    let mut top = column![search_bar.wrap().vertical_spacing(6)].spacing(8);

    // Keep Category and Sort pills inline when viewport has sufficient width without crowding.
    if !state.compact_width && !state.compact_height {
        let sort_segmented = segmented_control(
            vec![
                SegmentedItem {
                    id: Id::new("search-inline-sort-latest"),
                    label: "Latest",
                    icon: None,
                    active: filters.sorting.is_none()
                        || filters.sorting == Some(Sorting::DateAdded),
                    message: Message::SearchSelectSorting(Sorting::DateAdded),
                },
                SegmentedItem {
                    id: Id::new("search-inline-sort-relevance"),
                    label: "Relevance",
                    icon: None,
                    active: filters.sorting == Some(Sorting::Relevance),
                    message: Message::SearchSelectSorting(Sorting::Relevance),
                },
                SegmentedItem {
                    id: Id::new("search-inline-sort-toplist"),
                    label: "Toplist",
                    icon: None,
                    active: filters.sorting == Some(Sorting::Toplist),
                    message: Message::SearchSelectSorting(Sorting::Toplist),
                },
                SegmentedItem {
                    id: Id::new("search-inline-sort-random"),
                    label: "Random",
                    icon: None,
                    active: filters.sorting == Some(Sorting::Random),
                    message: Message::SearchSelectSorting(Sorting::Random),
                },
            ],
            true,
        );

        let quick_pills = row![
            focusable_button_with_radius(
                Id::new("search-inline-cat-general"),
                button(text("General").size(12).font(FONT_MEDIUM))
                    .padding([5, 11])
                    .style(pill_button_style(filters.categories.general)),
                Some(Message::SearchToggleCategory(Category::General)),
                8.0,
            ),
            focusable_button_with_radius(
                Id::new("search-inline-cat-anime"),
                button(text("Anime").size(12).font(FONT_MEDIUM))
                    .padding([5, 11])
                    .style(pill_button_style(filters.categories.anime)),
                Some(Message::SearchToggleCategory(Category::Anime)),
                8.0,
            ),
            focusable_button_with_radius(
                Id::new("search-inline-cat-people"),
                button(text("People").size(12).font(FONT_MEDIUM))
                    .padding([5, 11])
                    .style(pill_button_style(filters.categories.people)),
                Some(Message::SearchToggleCategory(Category::People)),
                8.0,
            ),
            sort_segmented,
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(6);
        top = top.push(quick_pills);
    }

    let mut active_chips: Vec<Element<'a, Message>> = Vec::new();
    if let Some(dim) = filters.atleast {
        active_chips.push(active_filter_chip(
            Id::new("search-chip-remove-atleast"),
            format!("Min {}x{}", dim.width, dim.height),
            None,
            Message::SearchRemoveAtleast,
        ));
    }
    for dim in &filters.resolutions {
        let param = format!("{}x{}", dim.width, dim.height);
        active_chips.push(active_filter_chip(
            Id::from(format!("search-chip-remove-res-{param}")),
            param.clone(),
            None,
            Message::SearchRemoveResolution(param),
        ));
    }
    for ratio in &filters.ratios {
        let param = ratio.as_str().to_string();
        active_chips.push(active_filter_chip(
            Id::from(format!("search-chip-remove-ratio-{param}")),
            param.clone(),
            None,
            Message::SearchRemoveRatio(param),
        ));
    }
    if let Some(hex) = filters.colors.as_deref() {
        active_chips.push(active_filter_chip(
            Id::new("search-chip-remove-color"),
            format!("#{hex}"),
            Some(hex),
            Message::SearchRemoveColor,
        ));
    }

    let mut status_row = row![].spacing(6).align_y(Alignment::Center);
    if !active_chips.is_empty() {
        for chip in active_chips {
            status_row = status_row.push(chip);
        }
    }
    if let Some(total) = state.controller.total() {
        status_row = status_row.push(
            text(format!("{total} matching wallpapers"))
                .size(12)
                .font(FONT_MONO)
                .color(palette::TEXT_SECONDARY),
        );
    }
    if filters.atleast.is_some()
        || !filters.resolutions.is_empty()
        || !filters.ratios.is_empty()
        || filters.colors.is_some()
        || state.controller.total().is_some()
    {
        top = top.push(status_row.wrap().vertical_spacing(6));
    }

    let grid = gallery_grid::view(GalleryGridView {
        kind: GalleryKind::Search,
        scrollable_id: state.scrollable_id,
        gallery_focus_id: state.gallery_focus_id,
        retry_focus_id: state.retry_focus_id,
        clear_filters_focus_id: Some(state.clear_filters_focus_id),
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
        empty_message: "No wallpapers matched your query and filters.",
        show_account_shortcut_on_unauthorized: state.is_guest,
        offline_cached_visible: state.offline_cached_visible,
        similarity_handoff_id: state.similarity_handoff_id,
        show_clear_filters: true,
        thumbnail_state: state.thumbnail_state,
    });

    column![top, grid]
        .spacing(12)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

pub struct SearchFiltersOverlayState<'a> {
    pub draft: &'a SearchFiltersDraft,
    pub applied_filters: &'a DiscoveryFilters,
    pub selectable_purity: PurityMask,
    pub input_ids: &'a SearchInputIds,
    pub apply_focus_id: &'a Id,
    pub clear_focus_id: &'a Id,
    pub cancel_focus_id: &'a Id,
    pub close_focus_id: &'a Id,
    pub compact_width: bool,
}

pub fn filters_overlay<'a>(state: SearchFiltersOverlayState<'a>) -> Element<'a, Message> {
    let draft = state.draft;
    let filters = &draft.filters;
    let draft_modified = draft.has_pending_changes(state.applied_filters);

    let category_row = row![
        text("Categories")
            .size(12)
            .font(FONT_MEDIUM)
            .color(palette::TEXT_SECONDARY),
        focusable_button_with_radius(
            Id::new("search-modal-cat-general"),
            button(text("General").size(12).font(FONT_MEDIUM))
                .padding([6, 12])
                .style(pill_button_style(filters.categories.general)),
            Some(Message::SearchToggleCategory(Category::General)),
            8.0,
        ),
        focusable_button_with_radius(
            Id::new("search-modal-cat-anime"),
            button(text("Anime").size(12).font(FONT_MEDIUM))
                .padding([6, 12])
                .style(pill_button_style(filters.categories.anime)),
            Some(Message::SearchToggleCategory(Category::Anime)),
            8.0,
        ),
        focusable_button_with_radius(
            Id::new("search-modal-cat-people"),
            button(text("People").size(12).font(FONT_MEDIUM))
                .padding([6, 12])
                .style(pill_button_style(filters.categories.people)),
            Some(Message::SearchToggleCategory(Category::People)),
            8.0,
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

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
            Id::new("search-modal-purity-sfw"),
            button(text("SFW").size(12).font(FONT_MEDIUM))
                .padding([6, 12])
                .style(pill_button_style(filters.purity.sfw)),
            Some(Message::SearchTogglePurity(Purity::Sfw)),
            8.0,
        ),
        focusable_button_with_radius(
            Id::new("search-modal-purity-sketchy"),
            button(text("Sketchy").size(12).font(FONT_MEDIUM))
                .padding([6, 12])
                .style(pill_button_style(filters.purity.sketchy)),
            Some(Message::SearchTogglePurity(Purity::Sketchy)),
            8.0,
        ),
        focusable_button_with_radius(
            Id::new("search-modal-purity-nsfw"),
            button(text(nsfw_label).size(12).font(FONT_MEDIUM))
                .padding([6, 12])
                .style(pill_button_style(filters.purity.nsfw)),
            Some(Message::SearchTogglePurity(Purity::Nsfw)),
            8.0,
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if filters.purity.nsfw && !state.selectable_purity.nsfw {
        purity_row = purity_row.push(
            text("Upstream enforces NSFW access for this session.")
                .size(11)
                .color(palette::WARNING),
        );
    }
    let purity_row = purity_row.wrap().vertical_spacing(6);

    let sort_items: Vec<SegmentedItem<'_, Message>> = ALL_SORTINGS
        .into_iter()
        .map(|option| SegmentedItem {
            id: Id::from(format!("search-modal-sort-{}", option.as_param())),
            label: sorting_label(option),
            icon: None,
            active: filters.sorting == Some(option),
            message: Message::SearchSelectSorting(option),
        })
        .collect();
    let order_items = vec![
        SegmentedItem {
            id: Id::new("search-modal-order-desc"),
            label: "Desc",
            icon: None,
            active: filters.order.is_none_or(|order| order == SortOrder::Desc),
            message: Message::SearchSelectOrder(SortOrder::Desc),
        },
        SegmentedItem {
            id: Id::new("search-modal-order-asc"),
            label: "Asc",
            icon: None,
            active: filters.order == Some(SortOrder::Asc),
            message: Message::SearchSelectOrder(SortOrder::Asc),
        },
    ];
    let sorting_row = row![
        text("Sort")
            .size(12)
            .font(FONT_MEDIUM)
            .color(palette::TEXT_SECONDARY),
        segmented_control(sort_items, true),
        segmented_control(order_items, true),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

    let status_note = if draft_modified {
        text("Unapplied draft changes — Apply to search or Cancel to keep current filters.")
            .size(12)
            .color(palette::WARNING)
    } else {
        text("Showing currently applied filters.")
            .size(12)
            .color(palette::TEXT_SECONDARY)
    };

    let filter_header = column![
        row![
            text("Search Filters")
                .size(18)
                .font(FONT_SEMIBOLD)
                .color(palette::TEXT_PRIMARY)
                .width(Length::Fill),
            FocusRing::new(
                state.close_focus_id.clone(),
                button(text("Close").size(12).font(FONT_MEDIUM))
                    .padding([6, 12])
                    .on_press(Message::DismissOverlay)
                    .style(pill_button_style(false)),
            )
            .on_activate(Message::DismissOverlay),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
        status_note,
        container(column![category_row, purity_row, sorting_row].spacing(8))
            .padding(12)
            .width(Length::Fill)
            .style(bento_card_style()),
    ]
    .spacing(12);

    let with_gap = |child: Element<'a, Message>| -> Element<'a, Message> {
        container(child)
            .padding(iced::Padding {
                top: 12.0,
                ..iced::Padding::ZERO
            })
            .into()
    };
    let toplist_range = if filters.sorting == Some(Sorting::Toplist) {
        let active_range = filters.top_range.unwrap_or(TopRange::OneMonth);
        let range_items: Vec<SegmentedItem<'_, Message>> = ALL_TOP_RANGES
            .into_iter()
            .map(|option| SegmentedItem {
                id: Id::from(format!("search-modal-range-{}", option.as_param())),
                label: top_range_label(option),
                icon: None,
                active: option == active_range,
                message: Message::SearchSelectTopRange(option),
            })
            .collect();
        let range_row = row![
            text("Toplist range")
                .size(12)
                .font(FONT_MEDIUM)
                .color(palette::TEXT_SECONDARY),
            segmented_control(range_items, true),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .wrap()
        .vertical_spacing(6);
        with_gap(range_row.into())
    } else {
        iced::widget::Space::new().into()
    };

    let res_presets = RESOLUTION_PRESETS.into_iter().fold(
        row![
            text("Resolutions")
                .size(12)
                .font(FONT_MEDIUM)
                .color(palette::TEXT_SECONDARY)
        ]
        .spacing(6),
        |r, (label, val)| {
            let active = draft
                .resolutions_input
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case(val));
            r.push(focusable_button_with_radius(
                Id::from(format!("search-preset-res-{val}")),
                button(text(label).size(12).font(FONT_MEDIUM))
                    .padding([5, 9])
                    .style(pill_button_style(active)),
                Some(Message::SearchPresetResolution(val.to_string())),
                8.0,
            ))
        },
    );

    let ratio_presets = RATIO_PRESETS.into_iter().fold(
        row![
            text("Ratios")
                .size(12)
                .font(FONT_MEDIUM)
                .color(palette::TEXT_SECONDARY)
        ]
        .spacing(6),
        |r, (label, val)| {
            let active = draft
                .ratios_input
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case(val));
            r.push(focusable_button_with_radius(
                Id::from(format!("search-preset-ratio-{val}")),
                button(text(label).size(12).font(FONT_MEDIUM))
                    .padding([5, 9])
                    .style(pill_button_style(active)),
                Some(Message::SearchPresetRatio(val.to_string())),
                8.0,
            ))
        },
    );

    let normalized_draft_color = draft
        .colors_input
        .trim()
        .trim_start_matches('#')
        .to_ascii_lowercase();
    let color_swatches = WALLHAVEN_COLOR_SWATCHES
        .into_iter()
        .enumerate()
        .fold(row![].spacing(5), |r, (idx, hex)| {
            let active = normalized_draft_color == hex;
            let color = parse_hex_color(hex).unwrap_or(palette::SURFACE_RAISED);
            let swatch =
                container(iced::widget::Space::new().width(18).height(18)).style(move |_| {
                    container::Style {
                        background: Some(color.into()),
                        border: Border {
                            color: if active {
                                palette::TEXT_PRIMARY
                            } else {
                                Color::from_rgba(1.0, 1.0, 1.0, 0.22)
                            },
                            width: if active { 2.0 } else { 1.0 },
                            radius: 6.0.into(),
                        },
                        ..Default::default()
                    }
                });
            r.push(focusable_button_with_radius(
                Id::from(format!("search-preset-color-{idx}")),
                button(swatch).padding(2).style(pill_button_style(active)),
                Some(Message::SearchPresetColor(hex.to_string())),
                7.0,
            ))
        })
        .wrap()
        .vertical_spacing(5);

    let inputs_row = row![
        text("At least").size(12).color(palette::TEXT_SECONDARY),
        FocusRing::observe_child(
            text_input("1920x1080", &draft.atleast_input)
                .id(state.input_ids.atleast.clone())
                .on_input(Message::SearchAtleastChanged)
                .on_submit(Message::SearchSubmit)
                .style(input_style())
                .padding(6)
                .width(Length::Fixed(108.0)),
        ),
        text("Exact res").size(12).color(palette::TEXT_SECONDARY),
        FocusRing::observe_child(
            text_input("1920x1080,2560x1440", &draft.resolutions_input)
                .id(state.input_ids.resolutions.clone())
                .on_input(Message::SearchResolutionsChanged)
                .on_submit(Message::SearchSubmit)
                .style(input_style())
                .padding(6)
                .width(Length::Fixed(170.0)),
        ),
        text("Ratios").size(12).color(palette::TEXT_SECONDARY),
        FocusRing::observe_child(
            text_input("16x9,21x9", &draft.ratios_input)
                .id(state.input_ids.ratios.clone())
                .on_input(Message::SearchRatiosChanged)
                .on_submit(Message::SearchSubmit)
                .style(input_style())
                .padding(6)
                .width(Length::Fixed(116.0)),
        ),
        text("Color").size(12).color(palette::TEXT_SECONDARY),
        FocusRing::observe_child(
            text_input("#336699", &draft.colors_input)
                .id(state.input_ids.colors.clone())
                .on_input(Message::SearchColorsChanged)
                .on_submit(Message::SearchSubmit)
                .style(input_style())
                .padding(6)
                .width(Length::Fixed(88.0)),
        ),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(8);

    let advanced_fields = container(
        column![
            res_presets
                .align_y(Alignment::Center)
                .wrap()
                .vertical_spacing(6),
            ratio_presets
                .align_y(Alignment::Center)
                .wrap()
                .vertical_spacing(6),
            inputs_row,
            text("Color Swatches")
                .size(12)
                .font(FONT_MEDIUM)
                .color(palette::TEXT_SECONDARY),
            color_swatches,
        ]
        .spacing(10),
    )
    .padding(12)
    .width(Length::Fill)
    .style(bento_card_style());

    let error = if let Some(error) = draft.error.as_deref() {
        with_gap(text(error).size(12).color(palette::ERROR_TEXT).into())
    } else {
        iced::widget::Space::new().into()
    };

    let ai_handoff = UnsupportedFeature::AiArtFilter.hand_off();
    let ai_handoff = handoff_disclosure_row(
        Id::new("search-modal-ai-handoff"),
        UnsupportedFeature::AiArtFilter.title(),
        UnsupportedFeature::AiArtFilter.explanation(),
        ai_handoff.label,
        Message::OpenUnsupportedFeature(UnsupportedFeature::AiArtFilter),
    );

    let footer_actions = row![
        FocusRing::new(
            state.apply_focus_id.clone(),
            button(text("Apply Filters").size(13).font(FONT_SEMIBOLD))
                .padding([8, 16])
                .on_press(Message::SearchSubmit)
                .style(primary_button_style()),
        )
        .on_activate(Message::SearchSubmit),
        FocusRing::new(
            state.clear_focus_id.clone(),
            button(text("Clear").size(13).font(FONT_MEDIUM))
                .padding([8, 14])
                .on_press(Message::SearchClear)
                .style(secondary_button_style()),
        )
        .on_activate(Message::SearchClear),
        FocusRing::new(
            state.cancel_focus_id.clone(),
            button(text("Cancel").size(13).font(FONT_MEDIUM))
                .padding([8, 14])
                .on_press(Message::DismissOverlay)
                .style(secondary_button_style()),
        )
        .on_activate(Message::DismissOverlay),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    // Range and feedback occupy fixed slots so the input and footer trees survive.
    let filter_col = column![
        filter_header,
        toplist_range,
        with_gap(advanced_fields.into()),
        error,
        with_gap(ai_handoff),
        with_gap(footer_actions.into()),
    ];

    let sheet_width = if state.compact_width {
        Length::Fill
    } else {
        Length::Fixed(680.0)
    };
    container(
        scrollable(filter_col)
            .style(slim_scrollable_style())
            .height(Length::Shrink),
    )
    .padding(20)
    .width(sheet_width)
    .style(floating_sheet_style())
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atleast_parser_accepts_blank_and_wxh_and_rejects_bad_values() {
        assert_eq!(parse_atleast_input(""), Ok(None));
        assert_eq!(parse_atleast_input("   "), Ok(None));
        assert_eq!(
            parse_atleast_input(" 1920x1080 "),
            Ok(Some(Dimensions::new(1920, 1080)))
        );
        assert!(parse_atleast_input("1920").is_err());
        assert!(parse_atleast_input("0x1080").is_err());
    }

    #[test]
    fn resolutions_parser_and_formatter_round_trip() {
        let parsed = parse_resolutions_input("1920x1080, 2560x1440").unwrap();
        assert_eq!(
            parsed,
            vec![Dimensions::new(1920, 1080), Dimensions::new(2560, 1440)]
        );
        assert_eq!(format_resolutions(&parsed), "1920x1080, 2560x1440");
        assert_eq!(
            parse_resolutions_input("").unwrap(),
            Vec::<Dimensions>::new()
        );
        assert!(parse_resolutions_input("1920x1080,").is_err());
    }

    #[test]
    fn ratios_parser_handles_numeric_and_named_ratios() {
        let parsed = parse_ratios_input("16x9, Landscape, portrait").unwrap();
        assert_eq!(
            parsed,
            vec![
                AspectRatio::new("16x9"),
                AspectRatio::new("landscape"),
                AspectRatio::new("portrait"),
            ]
        );
        assert_eq!(format_ratios(&parsed), "16x9, landscape, portrait");
        assert!(parse_ratios_input("square").is_err());
    }

    #[test]
    fn color_parser_normalizes_six_digit_hex_and_rejects_invalid_values() {
        assert_eq!(parse_color_input(""), Ok(None));
        assert_eq!(parse_color_input("#3366AA"), Ok(Some("3366aa".to_string())));
        assert_eq!(
            parse_color_input(" ff00aa "),
            Ok(Some("ff00aa".to_string()))
        );
        assert!(parse_color_input("3366a").is_err());
        assert!(parse_color_input("#zzzzzz").is_err());
    }
}
