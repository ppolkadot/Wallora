use std::ops::Range;

use iced::keyboard::{Key, key::Named};
use iced::widget::{Id, Space, button, column, container, row, scrollable, text};
use iced::{Alignment, Element, Length};
use wallora_core::domain::{
    DEFAULT_TILE_TARGET_WIDTH_PX, MAX_TILE_TARGET_WIDTH_PX, MIN_TILE_TARGET_WIDTH_PX, Wallpaper,
    WallpaperId,
};
use wallora_core::provider::ProviderError;
use wallora_core::services::{DiscoveryStatus, OPEN_ON_WALLHAVEN_LABEL};

use crate::icons::{Icon, icon};
use crate::message::{GalleryKind, Message, Route};
use crate::theme::{
    FONT_MEDIUM, FONT_SEMIBOLD, palette, primary_button_style, recessed_style,
    secondary_button_style, slim_scrollable_style, status_tint_style,
};
use crate::widgets::focus::{FocusRing, focusable_button};
use crate::widgets::scroll_chain::page_scroller;
use crate::widgets::thumbnail::{self, TILE_CARD_H, ThumbnailCardProps, ThumbnailViewState};

pub const TILE_GAP: f32 = 14.0;
pub const GRID_PADDING: f32 = 10.0;
/// Horizontal spacing within a Photos-style contact sheet; row pitch/keyboard navigation use TILE_GAP.
const CONTACT_SEAM: f32 = 5.0;
pub const SCROLLBAR_RESERVE: f32 = 10.0;
pub const OVERSCAN_ROWS: usize = 1;
pub const INFINITE_SCROLL_ROWS_THRESHOLD: f32 = 2.0;
/// Shortest tile the grid ever draws.
pub const MIN_TILE_HEIGHT: f32 = 132.0;
pub const SIDEBAR_WIDTH: f32 = 182.0;
pub const INSPECTOR_WIDTH: f32 = 320.0;
const INSPECTOR_DOCK_MIN_WIDTH: f32 = 1100.0;
pub const DEFAULT_WINDOW_SIZE: (f32, f32) = (1320.0, 840.0);
pub const COMPACT_MIN_WINDOW_SIZE: (f32, f32) = (640.0, 360.0);
/// Minimum logical client width at which compact header fits all 5 destinations without `Menu`.
pub const HEADER_SETTINGS_INLINE_MIN_WIDTH: f32 = 600.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellBreakpoint {
    Compact,
    Intermediate,
    Expanded,
}

/// Shared viewport metrics driving outer gutters, adaptive sidebar/inspector layout, Detail, and grids.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutMetrics {
    pub window_width: f32,
    pub window_height: f32,
    pub breakpoint: ShellBreakpoint,
    pub compact_height: bool,
    pub sidebar_collapsed: bool,
    pub sidebar_visible: bool,
    pub inspector_open: bool,
    pub inspector_docked: bool,
    pub horizontal_gutter: f32,
    pub vertical_gutter: f32,
    pub header_height: f32,
    pub gallery_toolbar_height: f32,
}

impl Default for LayoutMetrics {
    fn default() -> Self {
        Self::from_window(DEFAULT_WINDOW_SIZE.0, DEFAULT_WINDOW_SIZE.1)
    }
}

impl LayoutMetrics {
    pub fn from_window(width: f32, height: f32) -> Self {
        Self::from_window_state(width, height, false, false)
    }

    pub fn from_window_state(
        width: f32,
        height: f32,
        sidebar_collapsed: bool,
        inspector_open: bool,
    ) -> Self {
        let breakpoint = if width >= 1040.0 {
            ShellBreakpoint::Expanded
        } else if width >= 760.0 {
            ShellBreakpoint::Intermediate
        } else {
            ShellBreakpoint::Compact
        };
        let compact_height = height < 480.0;
        let sidebar_visible = breakpoint == ShellBreakpoint::Expanded && !sidebar_collapsed;
        let inspector_docked = inspector_open && width >= INSPECTOR_DOCK_MIN_WIDTH;

        let horizontal_gutter = match breakpoint {
            ShellBreakpoint::Expanded => 20.0,
            ShellBreakpoint::Intermediate => 18.0,
            ShellBreakpoint::Compact => 14.0,
        };
        // Windows below 300 px tall (a 720x370 work area at 150% scale) trim the gutter further
        // so one full tile row still fits.
        let vertical_gutter = if height < 300.0 {
            4.0
        } else if compact_height {
            8.0
        } else {
            14.0
        };
        let header_height = if compact_height || breakpoint == ShellBreakpoint::Compact {
            44.0
        } else {
            52.0
        };
        let gallery_toolbar_height = if compact_height { 44.0 } else { 52.0 };

        Self {
            window_width: width,
            window_height: height,
            breakpoint,
            compact_height,
            sidebar_collapsed,
            sidebar_visible,
            inspector_open,
            inspector_docked,
            horizontal_gutter,
            vertical_gutter,
            header_height,
            gallery_toolbar_height,
        }
    }

    pub fn is_compact_width(self) -> bool {
        self.breakpoint == ShellBreakpoint::Compact
    }

    /// Moves `Settings` behind a labelled `Menu` only when the compact top header would overflow.
    pub fn show_settings_in_menu(self) -> bool {
        self.window_width < HEADER_SETTINGS_INLINE_MIN_WIDTH
    }

    pub fn can_dock_inspector(self) -> bool {
        self.window_width >= INSPECTOR_DOCK_MIN_WIDTH
    }

    pub fn header_account_max_chars(self) -> usize {
        match self.breakpoint {
            ShellBreakpoint::Compact => 11,
            ShellBreakpoint::Intermediate => 14,
            ShellBreakpoint::Expanded => 18,
        }
    }

    pub fn body_width(self) -> f32 {
        let sidebar_used = if self.sidebar_visible {
            SIDEBAR_WIDTH
        } else {
            0.0
        };
        (self.window_width - sidebar_used - self.horizontal_gutter * 2.0).max(220.0)
    }

    pub fn gallery_avail_width(
        self,
        has_secondary_sidebar: bool,
        secondary_width: f32,
        has_inspector: bool,
    ) -> f32 {
        let mut w = self.body_width();
        if has_secondary_sidebar && self.breakpoint != ShellBreakpoint::Compact {
            w -= secondary_width + 16.0;
        }
        if has_inspector && self.inspector_docked {
            w -= INSPECTOR_WIDTH + 16.0;
        }
        w.max(220.0)
    }

    pub fn gallery_avail_height(self) -> f32 {
        // The unified window titlebar now spans the source rail as well as the content pane.
        let top_bar = self.header_height + self.gallery_toolbar_height;
        (self.window_height - top_bar - self.vertical_gutter * 2.0).max(120.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridKey {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Activate,
    /// `R`: retry the selected tile's failed thumbnail (keyboard path to the tile's Retry button).
    RetryThumbnail,
}

impl GridKey {
    pub fn from_iced_key(key: &Key) -> Option<Self> {
        match key {
            Key::Named(Named::ArrowLeft) => Some(Self::Left),
            Key::Named(Named::ArrowRight) => Some(Self::Right),
            Key::Named(Named::ArrowUp) => Some(Self::Up),
            Key::Named(Named::ArrowDown) => Some(Self::Down),
            Key::Named(Named::PageUp) => Some(Self::PageUp),
            Key::Named(Named::PageDown) => Some(Self::PageDown),
            Key::Named(Named::Home) => Some(Self::Home),
            Key::Named(Named::End) => Some(Self::End),
            Key::Named(Named::Enter) => Some(Self::Activate),
            Key::Character(ch) if ch.eq_ignore_ascii_case("r") => Some(Self::RetryThumbnail),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct GridMetrics {
    pub window_width: f32,
    pub avail_width: f32,
    pub viewport_width: Option<f32>,
    pub viewport_height: f32,
    pub scroll_y: f32,
    pub tile_target_width: f32,
    pub compact_height: bool,
}

impl Default for GridMetrics {
    fn default() -> Self {
        let layout = LayoutMetrics::default();
        Self {
            window_width: layout.window_width,
            avail_width: layout.body_width(),
            viewport_width: None,
            viewport_height: layout.gallery_avail_height(),
            scroll_y: 0.0,
            tile_target_width: f32::from(DEFAULT_TILE_TARGET_WIDTH_PX),
            compact_height: layout.compact_height,
        }
    }
}

impl GridMetrics {
    #[cfg(test)]
    pub fn set_window_size(&mut self, width: f32, height: f32) {
        let layout = LayoutMetrics::from_window(width, height);
        self.set_layout_with_compact(
            width,
            layout.body_width(),
            layout.gallery_avail_height(),
            layout.compact_height,
        );
    }

    pub fn set_layout(&mut self, window_width: f32, avail_width: f32, avail_height: f32) {
        self.window_width = window_width;
        self.avail_width = avail_width.max(220.0);
        self.viewport_width = None;
        self.viewport_height = avail_height.max(120.0);
    }

    pub fn set_layout_with_compact(
        &mut self,
        window_width: f32,
        avail_width: f32,
        avail_height: f32,
        compact_height: bool,
    ) {
        self.set_layout(window_width, avail_width, avail_height);
        self.compact_height = compact_height;
    }

    pub fn set_tile_target_width(&mut self, target_px: u16) {
        self.tile_target_width =
            f32::from(target_px.clamp(MIN_TILE_TARGET_WIDTH_PX, MAX_TILE_TARGET_WIDTH_PX));
    }

    pub fn update_scroll(&mut self, offset_y: f32, viewport_width: f32, viewport_height: f32) {
        self.scroll_y = offset_y.max(0.0);
        if viewport_width > 0.0 {
            self.viewport_width = Some(viewport_width);
        }
        if viewport_height > 0.0 {
            self.viewport_height = viewport_height;
        }
    }

    pub fn usable_width(&self) -> f32 {
        let avail = self.viewport_width.unwrap_or(self.avail_width).max(220.0);
        (avail - GRID_PADDING * 2.0 - SCROLLBAR_RESERVE).max(200.0)
    }

    pub fn columns(&self) -> usize {
        let usable = self.usable_width();
        let target = self.tile_target_width.clamp(
            f32::from(MIN_TILE_TARGET_WIDTH_PX),
            f32::from(MAX_TILE_TARGET_WIDTH_PX),
        );
        ((usable + TILE_GAP) / (target + TILE_GAP)).floor().max(1.0) as usize
    }

    pub fn tile_width(&self) -> f32 {
        let usable = self.usable_width();
        let cols = self.columns() as f32;
        ((usable - TILE_GAP * (cols - 1.0)) / cols).max(160.0)
    }

    pub fn tile_height(&self) -> f32 {
        let max_h = if self.compact_height {
            // Short windows shrink the tile (never below the 132 px floor) so one whole row, plus
            // the grid padding above it, fits the gallery viewport instead of being cut off.
            TILE_CARD_H.min(
                (self.viewport_height - GRID_PADDING)
                    .floor()
                    .max(MIN_TILE_HEIGHT),
            )
        } else {
            340.0
        };
        (self.tile_width() / 1.6)
            .round()
            .clamp(MIN_TILE_HEIGHT, max_h)
    }

    pub fn row_height(&self) -> f32 {
        self.tile_height() + TILE_GAP
    }

    pub fn total_rows(&self, item_count: usize) -> usize {
        if item_count == 0 {
            return 0;
        }
        item_count.div_ceil(self.columns())
    }

    pub fn total_content_height(&self, item_count: usize) -> f32 {
        let rows = self.total_rows(item_count);
        if rows == 0 {
            return 0.0;
        }
        GRID_PADDING * 2.0 + rows as f32 * self.row_height() - TILE_GAP
    }

    pub fn clamped_scroll_y(&self, item_count: usize) -> f32 {
        let max_offset = (self.total_content_height(item_count) - self.viewport_height).max(0.0);
        self.scroll_y.min(max_offset)
    }

    /// Inclusive visible row range with [`OVERSCAN_ROWS`] padding above and below.
    pub fn visible_row_range(&self, item_count: usize) -> (usize, usize) {
        let total = self.total_rows(item_count);
        if total == 0 {
            return (0, 0);
        }
        let rh = self.row_height();
        // Iced clamps its translation as soon as content or the viewport changes.
        // Use the same bounded row offset before the next viewport event arrives.
        let grid_scroll = (self.clamped_scroll_y(item_count) - GRID_PADDING).max(0.0);
        let first = ((grid_scroll / rh).floor().max(0.0) as usize).saturating_sub(OVERSCAN_ROWS);
        let last_visible =
            (((grid_scroll + self.viewport_height - 1.0).max(0.0) / rh).floor()) as usize;
        let last = (last_visible + OVERSCAN_ROWS).min(total.saturating_sub(1));
        (first.min(last), last)
    }

    pub fn visible_item_range(&self, item_count: usize) -> Range<usize> {
        if item_count == 0 {
            return 0..0;
        }
        let cols = self.columns();
        let (first_row, last_row) = self.visible_row_range(item_count);
        let start = first_row.saturating_mul(cols).min(item_count);
        let end = (last_row + 1).saturating_mul(cols).min(item_count);
        start..end
    }

    pub fn is_near_bottom(&self, item_count: usize, content_height: Option<f32>) -> bool {
        if item_count == 0 {
            return false;
        }
        let total_height = content_height.unwrap_or_else(|| self.total_content_height(item_count));
        if total_height <= 0.0 {
            return false;
        }
        let remaining = total_height - (self.scroll_y + self.viewport_height);
        remaining <= self.row_height() * INFINITE_SCROLL_ROWS_THRESHOLD
    }

    pub fn page_jump_rows(&self) -> usize {
        ((self.viewport_height / self.row_height()).floor() as usize).max(1)
    }

    pub fn move_selection(
        &self,
        current: Option<usize>,
        item_count: usize,
        key: GridKey,
    ) -> Option<usize> {
        if item_count == 0 {
            return None;
        }
        let last = item_count - 1;
        let Some(curr) = current else {
            return match key {
                GridKey::Activate | GridKey::RetryThumbnail => None,
                GridKey::End => Some(last),
                _ => Some(0),
            };
        };
        let curr = curr.min(last);
        let cols = self.columns();
        let page_step = cols.saturating_mul(self.page_jump_rows());
        let next = match key {
            GridKey::Left => curr.saturating_sub(1),
            GridKey::Right => (curr + 1).min(last),
            GridKey::Up => curr.saturating_sub(cols),
            GridKey::Down => (curr + cols).min(last),
            GridKey::PageUp => curr.saturating_sub(page_step),
            GridKey::PageDown => (curr + page_step).min(last),
            GridKey::Home => 0,
            GridKey::End => last,
            GridKey::Activate | GridKey::RetryThumbnail => curr,
        };
        Some(next)
    }

    pub fn scroll_target_for(&self, selected: usize) -> Option<f32> {
        let cols = self.columns();
        let row_idx = selected / cols;
        let rh = self.row_height();
        let top = if row_idx == 0 {
            0.0
        } else {
            GRID_PADDING + row_idx as f32 * rh
        };
        let bottom = GRID_PADDING + row_idx as f32 * rh + self.tile_height();
        if top < self.scroll_y {
            Some(top)
        } else if bottom > self.scroll_y + self.viewport_height {
            Some((bottom - self.viewport_height).max(0.0))
        } else {
            None
        }
    }
}

/// Justify a row's photo wells by the real aspect of each source. Use a fixed row height
/// and item count so paging, vertical virtualization and arrow-key neighbour indices stay stable.
/// Only a full row spans the sheet: a single final photo never balloons to the window width.
fn contact_widths(same_width: f32, aspects: &[f32]) -> Vec<f32> {
    let n = aspects.len();
    if n == 0 {
        return Vec::new();
    }
    let minimum = 160.0;
    if n == 1 {
        return vec![same_width.max(minimum)];
    }
    let budget =
        same_width.max(minimum) * n as f32 + (TILE_GAP - CONTACT_SEAM) * n.saturating_sub(1) as f32;
    let weights: Vec<f32> = aspects
        .iter()
        .map(|&a| {
            if a.is_finite() && a > 0.0 {
                a.clamp(0.60, 2.6)
            } else {
                1.6
            }
        })
        .collect();
    let mut remaining = budget;
    let mut weight: f32 = weights.iter().sum();
    let mut widths = vec![0.0; n];
    // Reserve the caption's minimum first for portraits that otherwise would get squeezed out.
    while let Some(i) =
        (0..n).find(|&i| widths[i] == 0.0 && remaining * weights[i] / weight < minimum)
    {
        widths[i] = minimum;
        remaining -= minimum;
        weight -= weights[i];
    }
    for (w, aspect) in widths.iter_mut().zip(weights) {
        if *w == 0.0 {
            *w = remaining * aspect / weight;
        }
    }
    widths
}

pub struct GalleryGridView<'a, F>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    pub kind: GalleryKind,
    pub scrollable_id: &'a Id,
    pub gallery_focus_id: &'a Id,
    pub retry_focus_id: &'a Id,
    pub clear_filters_focus_id: Option<&'a Id>,
    pub metrics: &'a GridMetrics,
    pub items: &'a [Wallpaper],
    pub status: &'a DiscoveryStatus,
    pub is_loading: bool,
    pub total: Option<u64>,
    /// More pages exist and none is in flight (drives the footer "Load more").
    pub can_load_more: bool,
    pub selected: Option<usize>,
    pub hovered: Option<usize>,
    pub hover_scale: f32,
    pub tile_fit_cover: bool,
    pub always_show_meta: bool,
    pub solid_fallback: bool,
    pub empty_message: &'a str,
    pub show_account_shortcut_on_unauthorized: bool,
    pub offline_cached_visible: bool,
    pub similarity_handoff_id: Option<&'a WallpaperId>,
    pub show_clear_filters: bool,
    pub thumbnail_state: F,
}

fn gallery_empty_refresh_id(kind: GalleryKind) -> Id {
    Id::from(format!("gallery-{kind:?}-empty-refresh"))
}

fn gallery_error_account_id(kind: GalleryKind) -> Id {
    Id::from(format!("gallery-{kind:?}-error-account"))
}

pub fn gallery_load_more_id(kind: GalleryKind) -> Id {
    Id::from(format!("gallery-{kind:?}-load-more"))
}

fn gallery_similar_handoff_id(kind: GalleryKind) -> Id {
    Id::from(format!("gallery-{kind:?}-similar-handoff"))
}

pub fn view<'a, F>(state: GalleryGridView<'a, F>) -> Element<'a, Message>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    if state.items.is_empty() {
        return empty_or_error_state(&state);
    }

    let cols = state.metrics.columns();
    let tile_w = state.metrics.tile_width();
    let tile_h = state.metrics.tile_height();
    let total_rows = state.metrics.total_rows(state.items.len());
    let (first_row, last_row) = state.metrics.visible_row_range(state.items.len());
    let rh = state.metrics.row_height();

    let mut grid_rows = column![].spacing(TILE_GAP);
    if first_row > 0 {
        let top_height = (first_row as f32 * rh - TILE_GAP).max(0.0);
        grid_rows = grid_rows.push(Space::new().height(top_height));
    }

    for r in first_row..=last_row {
        let start = r * cols;
        let row_items = &state.items[start..(start + cols).min(state.items.len())];
        let aspects: Vec<f32> = row_items
            .iter()
            .map(|wallpaper| wallpaper.dimension_x as f32 / wallpaper.dimension_y as f32)
            .collect();
        let widths = contact_widths(tile_w, &aspects);
        let mut r_row = row![].spacing(CONTACT_SEAM);
        for (c, (wallpaper, width)) in row_items.iter().zip(widths).enumerate() {
            let idx = start + c;
            let thumb_state = (state.thumbnail_state)(wallpaper);
            let is_hovered = state.hovered == Some(idx);
            let tile_scale = if is_hovered { state.hover_scale } else { 1.0 };
            r_row = r_row.push(thumbnail::view(ThumbnailCardProps {
                kind: state.kind,
                index: idx,
                wallpaper,
                state: thumb_state,
                selected: state.selected == Some(idx),
                hovered: is_hovered,
                width,
                height: tile_h,
                hover_scale: tile_scale,
                tile_fit_cover: state.tile_fit_cover,
                always_show_meta: state.always_show_meta,
                solid_fallback: state.solid_fallback,
            }));
        }
        grid_rows = grid_rows.push(r_row);
    }

    let remaining_rows = total_rows.saturating_sub(last_row + 1);
    if remaining_rows > 0 {
        let bottom_height = (remaining_rows as f32 * rh - TILE_GAP).max(0.0);
        grid_rows = grid_rows.push(Space::new().height(bottom_height));
    }

    let footer: Element<'a, Message> = match state.status {
        DiscoveryStatus::Failed { error, .. } => {
            let retry_btn = FocusRing::new(
                state.retry_focus_id.clone(),
                button(text("Retry").size(13).font(FONT_SEMIBOLD))
                    .padding([7, 16])
                    .on_press(Message::GalleryRetry(state.kind))
                    .style(primary_button_style()),
            )
            .on_activate(Message::GalleryRetry(state.kind))
            .radius(999.0);

            let mut footer_row = row![
                text(error.user_message())
                    .size(13)
                    .color(palette::ERROR_TEXT),
                retry_btn,
            ]
            .spacing(12)
            .align_y(Alignment::Center);

            if *error == ProviderError::Forbidden
                && let Some(similar_id) = state.similarity_handoff_id
            {
                footer_row = footer_row.push(
                    text("Wallhaven refused this similar search")
                        .size(13)
                        .color(palette::WARNING),
                );
                footer_row = footer_row.push(focusable_button(
                    gallery_similar_handoff_id(state.kind),
                    button(text(OPEN_ON_WALLHAVEN_LABEL).size(13))
                        .padding([7, 14])
                        .style(secondary_button_style()),
                    Some(Message::SearchOpenSimilarWallpaperHandOff(
                        similar_id.clone(),
                    )),
                ));
            }

            container(footer_row.wrap().vertical_spacing(8))
                .padding([12, 0])
                .into()
        }
        _ if state.is_loading => container(
            text("Loading more wallpapers…")
                .size(13)
                .font(FONT_MEDIUM)
                .color(palette::TEXT_SECONDARY),
        )
        .padding([12, 0])
        .into(),
        _ => {
            let summary = match state.total {
                Some(total) => format!("Showing {} of {} wallpapers", state.items.len(), total),
                None => format!("Showing {} wallpapers", state.items.len()),
            };
            let mut footer_row = row![
                text(summary)
                    .size(12)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_SECONDARY)
            ]
            .spacing(12)
            .align_y(Alignment::Center);
            // Iced emits no scroll events when the content does not overflow, so a short page on
            // a tall window could never paginate. An explicit button always offers the next page.
            if state.can_load_more {
                footer_row = footer_row.push(focusable_button(
                    gallery_load_more_id(state.kind),
                    button(text("Load more").size(12).font(FONT_SEMIBOLD))
                        .padding([6, 14])
                        .style(secondary_button_style()),
                    Some(Message::GalleryLoadMore(state.kind)),
                ));
            }
            container(footer_row).padding([12, 0]).into()
        }
    };
    grid_rows = grid_rows
        .push(container(footer).style(crate::theme::reading_tint_style(!state.solid_fallback)));

    let kind = state.kind;
    let grid_scroll = FocusRing::new(
        state.gallery_focus_id.clone(),
        page_scroller(
            state.scrollable_id.clone(),
            scrollable(container(grid_rows).padding(GRID_PADDING))
                .id(state.scrollable_id.clone())
                .width(Length::Fill)
                .height(Length::Fill)
                .style(slim_scrollable_style())
                .on_scroll(move |vp| Message::GalleryScrolled {
                    kind,
                    offset_y: vp.absolute_offset().y,
                    viewport_width: vp.bounds().width,
                    viewport_height: vp.bounds().height,
                    content_height: vp.content_bounds().height,
                }),
        ),
    )
    .on_command_wheel(|y| Message::AdjustTileTargetWidth(if y > 0.0 { 24 } else { -24 }))
    .focus_on_click(true)
    .radius(12.0);

    let offline_banner: Element<'_, Message> = if state.offline_cached_visible {
        container(
            container(
                row![
                    icon(Icon::WifiOff, 14.0, palette::WARNING),
                    text("Offline. Showing cached wallpapers")
                        .size(13)
                        .font(FONT_MEDIUM)
                        .color(palette::WARNING),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding([8, 12])
            .width(Length::Fill)
            .style(status_tint_style(palette::WARNING)),
        )
        .padding(iced::Padding {
            bottom: 8.0,
            ..iced::Padding::ZERO
        })
        .into()
    } else {
        Space::new().into()
    };
    // Keep the scrollable in the same widget-tree slot when the banner changes.
    column![offline_banner, grid_scroll]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// The number of placeholders describes the viewport only, never fake items or progress.
fn skeleton_shape(metrics: &GridMetrics) -> (usize, usize) {
    let columns = metrics.columns().clamp(1, 10);
    let rows = if metrics.compact_height {
        1
    } else {
        ((metrics.viewport_height / metrics.row_height().max(1.0)).ceil() as usize).clamp(1, 2)
    };
    (columns, rows)
}

fn search_loading_sheet<'a>(metrics: &GridMetrics, native_backdrop: bool) -> Element<'a, Message> {
    use crate::theme::{hc, is_high_contrast};
    let (columns, rows) = skeleton_shape(metrics);
    let label = container(
        text("Loading wallpapers\u{2026}")
            .size(13)
            .font(FONT_MEDIUM)
            .color(palette::TEXT_SECONDARY),
    )
    .style(crate::theme::reading_tint_style(native_backdrop));
    let mut sheet = column![label].spacing(8);
    for _ in 0..rows {
        let mut placeholders = row![].spacing(CONTACT_SEAM);
        for _ in 0..columns {
            // Static by design: no shimmer, thumbnail URLs, modelled percentage or focus stops.
            let shape = container(Space::new().width(Length::Fill).height(Length::Fill))
                .width(Length::Fill)
                .height((metrics.tile_height() - 35.0).max(56.0))
                .style(|theme| iced::widget::container::Style {
                    background: Some(
                        if is_high_contrast(theme) {
                            hc::FACE
                        } else {
                            palette::SURFACE
                        }
                        .into(),
                    ),
                    border: iced::Border {
                        color: if is_high_contrast(theme) {
                            hc::TEXT
                        } else {
                            palette::BORDER_SUBTLE
                        },
                        width: 1.0,
                        ..Default::default()
                    },
                    ..Default::default()
                });
            placeholders = placeholders.push(shape);
        }
        sheet = sheet.push(placeholders.width(Length::Fill));
    }
    container(sheet)
        .padding(GRID_PADDING)
        .width(Length::Fill)
        .height(Length::Fill)
        .clip(true)
        .into()
}

fn empty_or_error_state<'a, F>(state: &GalleryGridView<'a, F>) -> Element<'a, Message>
where
    F: Fn(&Wallpaper) -> ThumbnailViewState<'a>,
{
    if state.kind == GalleryKind::Search && matches!(state.status, DiscoveryStatus::Loading) {
        return search_loading_sheet(state.metrics, !state.solid_fallback);
    }
    let inner: Element<'a, Message> = match state.status {
        // Idle means no request has been made. Never claim a load just to fill the canvas.
        DiscoveryStatus::Idle if state.kind == GalleryKind::Search => {
            column![
            text("What do you want on your desktop?").size(19).font(FONT_SEMIBOLD)
                .color(palette::TEXT_PRIMARY),
            text("Try a subject like mountains, or use @username to find an uploader's wallpapers.")
                .size(13).color(palette::TEXT_SECONDARY),
        ]
            .spacing(6)
            .into()
        }
        DiscoveryStatus::Idle => text("No wallpapers loaded yet.")
            .size(15)
            .font(FONT_MEDIUM)
            .color(palette::TEXT_SECONDARY)
            .into(),
        DiscoveryStatus::Loading => text("Loading wallpapers\u{2026}")
            .size(15)
            .font(FONT_MEDIUM)
            .color(palette::TEXT_SECONDARY)
            .into(),
        DiscoveryStatus::Empty => {
            let mut actions = row![focusable_button(
                gallery_empty_refresh_id(state.kind),
                button(
                    row![
                        icon(Icon::Refresh, 14.0, palette::TEXT_PRIMARY),
                        text("Refresh").size(13).font(FONT_MEDIUM),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center)
                )
                .padding([8, 16])
                .style(secondary_button_style()),
                Some(Message::GalleryRefresh(state.kind)),
            )]
            .spacing(10)
            .align_y(Alignment::Center);
            if state.show_clear_filters {
                let clear_btn: Element<'a, Message> =
                    if let Some(clear_id) = state.clear_filters_focus_id {
                        FocusRing::new(
                            clear_id.clone(),
                            button(text("Clear filters").size(13).font(FONT_MEDIUM))
                                .padding([8, 16])
                                .on_press(Message::SearchClearFilters)
                                .style(secondary_button_style()),
                        )
                        .on_activate(Message::SearchClearFilters)
                        .radius(crate::theme::glass::RADIUS_CONTROL)
                        .into()
                    } else {
                        button(text("Clear filters").size(13).font(FONT_MEDIUM))
                            .padding([8, 16])
                            .on_press(Message::SearchClearFilters)
                            .style(secondary_button_style())
                            .into()
                    };
                actions = actions.push(clear_btn);
            }
            let next = match state.kind {
                GalleryKind::Search => "Try a broader keyword or change your filters.",
                GalleryKind::Home => "Switch feeds or refresh to check again.",
                _ => "Refresh to check this gallery again.",
            };
            column![
                text(state.empty_message)
                    .size(18)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_PRIMARY),
                text(next).size(13).color(palette::TEXT_SECONDARY),
                actions.wrap().vertical_spacing(6),
            ]
            .spacing(8)
            .into()
        }
        DiscoveryStatus::Failed { error, .. } => {
            let mut actions = row![
                FocusRing::new(
                    state.retry_focus_id.clone(),
                    button(text("Retry").size(13).font(FONT_SEMIBOLD))
                        .padding([8, 18])
                        .on_press(Message::GalleryRetry(state.kind))
                        .style(primary_button_style()),
                )
                .on_activate(Message::GalleryRetry(state.kind))
                .radius(999.0),
            ]
            .spacing(10)
            .align_y(Alignment::Center);

            if *error == ProviderError::Unauthorized && state.show_account_shortcut_on_unauthorized
            {
                actions = actions.push(focusable_button(
                    gallery_error_account_id(state.kind),
                    button(text("Open Account").size(13))
                        .padding([8, 16])
                        .style(secondary_button_style()),
                    Some(Message::Navigate(Route::Account)),
                ));
            }

            let is_similar_forbidden =
                *error == ProviderError::Forbidden && state.similarity_handoff_id.is_some();
            if is_similar_forbidden && let Some(similar_id) = state.similarity_handoff_id {
                actions = actions.push(focusable_button(
                    gallery_similar_handoff_id(state.kind),
                    button(text(OPEN_ON_WALLHAVEN_LABEL).size(13))
                        .padding([8, 16])
                        .style(secondary_button_style()),
                    Some(Message::SearchOpenSimilarWallpaperHandOff(
                        similar_id.clone(),
                    )),
                ));
            }

            let (heading, heading_color) = match error {
                ProviderError::RateLimited { .. } => ("Rate limit reached", palette::WARNING),
                ProviderError::Forbidden if is_similar_forbidden => {
                    ("Wallhaven refused this similar search", palette::ERROR_TEXT)
                }
                _ => ("Could not load wallpapers", palette::ERROR_TEXT),
            };

            column![
                text(heading)
                    .size(18)
                    .font(FONT_SEMIBOLD)
                    .color(heading_color),
                text(error.user_message())
                    .size(13)
                    .color(palette::TEXT_SECONDARY),
                actions.wrap().vertical_spacing(6),
            ]
            .spacing(8)
            .into()
        }
        DiscoveryStatus::Ready => text("No wallpapers loaded.")
            .size(14)
            .color(palette::TEXT_SECONDARY)
            .into(),
    };

    // Status occupies the same library canvas as the results. A bounded reading column
    // keeps recovery next to the actual error; a short window can scroll to each action.
    let notice = container(inner)
        .padding(if state.metrics.compact_height { 10 } else { 18 })
        .max_width(480)
        .width(Length::Fill)
        .style(recessed_style(10.0));
    container(
        scrollable(
            container(notice).style(crate::theme::reading_tint_style(!state.solid_fallback)),
        )
        .style(slim_scrollable_style())
        .height(Length::Shrink),
    )
    .max_width(490)
    .width(Length::Fill)
    .padding([4, 6])
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_skeleton_follows_gallery_columns_and_limits_short_windows() {
        let mut m = GridMetrics::default();
        m.set_window_size(480.0, 247.0);
        assert_eq!(skeleton_shape(&m), (m.columns(), 1));
        m.set_window_size(1600.0, 900.0);
        assert_eq!(skeleton_shape(&m), (m.columns(), 2));
    }

    #[test]
    fn justified_sheet_respects_photo_aspects_floor_and_an_incomplete_last_row() {
        let full = contact_widths(310.0, &[0.6, 1.6, 2.5]);
        assert!((full[0] - 160.0).abs() < 0.01);
        assert!(full[2] > full[1] + 80.0);
        let row_width: f32 = full.iter().sum::<f32>() + 2.0 * CONTACT_SEAM;
        assert!((row_width - (3.0 * 310.0 + 2.0 * TILE_GAP)).abs() < 0.01);
        assert_eq!(contact_widths(310.0, &[1.7]), vec![310.0]);
        let unknown = contact_widths(200.0, &[0.0, f32::NAN, f32::INFINITY]);
        assert!(unknown.iter().all(|&w| w.is_finite() && w >= 160.0));
        assert!((unknown[0] - unknown[2]).abs() < 0.01);
        assert!(contact_widths(310.0, &[]).is_empty());
    }

    #[test]
    fn columns_adapt_to_viewport_zoom_and_high_res_widths() {
        let mut m = GridMetrics::default();
        assert_eq!(m.columns(), 3);

        m.set_tile_target_width(220);
        m.update_scroll(0.0, 2400.0, 1200.0);
        assert!(m.columns() >= 9);

        m.set_tile_target_width(540);
        assert_eq!(m.columns(), 4);

        m.set_window_size(500.0, 800.0);
        m.set_tile_target_width(300);
        assert_eq!(m.columns(), 1);
    }

    #[test]
    fn layout_metrics_cover_breakpoints_sidebar_inspector_and_compact_720x370() {
        let cases = [
            (640.0, ShellBreakpoint::Compact, false, 14.0, 1usize),
            (700.0, ShellBreakpoint::Compact, false, 14.0, 2usize),
            (759.0, ShellBreakpoint::Compact, false, 14.0, 2usize),
            (760.0, ShellBreakpoint::Intermediate, false, 18.0, 2usize),
            (1039.0, ShellBreakpoint::Intermediate, false, 18.0, 3usize),
            (1040.0, ShellBreakpoint::Expanded, true, 20.0, 2usize),
            (1280.0, ShellBreakpoint::Expanded, true, 20.0, 3usize),
        ];
        for (width, expected_bp, expected_sidebar, expected_gutter, expected_cols) in cases {
            let layout = LayoutMetrics::from_window(width, 800.0);
            assert_eq!(layout.breakpoint, expected_bp, "width {width}");
            assert_eq!(layout.sidebar_visible, expected_sidebar, "width {width}");
            assert_eq!(layout.horizontal_gutter, expected_gutter, "width {width}");
            let mut m = GridMetrics::default();
            m.set_layout_with_compact(
                width,
                layout.body_width(),
                layout.gallery_avail_height(),
                layout.compact_height,
            );
            assert_eq!(m.columns(), expected_cols, "width {width}");
        }

        // Docking the inspector reduces available gallery width cleanly on wide desktops.
        let docked = LayoutMetrics::from_window_state(1600.0, 900.0, false, true);
        assert!(docked.inspector_docked);
        assert!(
            docked.gallery_avail_width(false, 0.0, true)
                < docked.gallery_avail_width(false, 0.0, false)
        );

        // Compact 720x370: compact height (<480), accurate gallery height, >=1 full tile row.
        let compact = LayoutMetrics::from_window(720.0, 370.0);
        assert_eq!(compact.breakpoint, ShellBreakpoint::Compact);
        assert!(compact.compact_height);
        assert!(!compact.sidebar_visible);
        let mut m = GridMetrics::default();
        m.set_layout_with_compact(
            720.0,
            compact.body_width(),
            compact.gallery_avail_height(),
            compact.compact_height,
        );
        assert_eq!(m.columns(), 2);
        assert!(m.viewport_height >= m.tile_height());
        assert!(m.tile_height() >= TILE_CARD_H);
    }

    #[test]
    fn visible_row_and_item_ranges_include_overscan_only() {
        let mut m = GridMetrics {
            window_width: 1280.0,
            viewport_width: Some(1240.0),
            viewport_height: 420.0,
            scroll_y: 0.0,
            ..GridMetrics::default()
        };
        m.set_tile_target_width(280);
        let cols = m.columns();
        assert_eq!(cols, 4);
        let (first, last) = m.visible_row_range(40);
        assert_eq!(first, 0);
        assert!(last >= 2);
        assert_eq!(m.visible_item_range(40), 0..((last + 1) * cols));
    }

    #[test]
    fn near_bottom_triggers_within_threshold_rows() {
        let m = GridMetrics {
            window_width: 1280.0,
            viewport_width: Some(1200.0),
            viewport_height: 500.0,
            scroll_y: 0.0,
            ..GridMetrics::default()
        };
        assert!(!m.is_near_bottom(40, None));

        let near = GridMetrics {
            scroll_y: m.total_content_height(40) - m.viewport_height - 100.0,
            ..m.clone()
        };
        assert!(near.is_near_bottom(40, None));
        assert!(!near.is_near_bottom(0, None));
    }

    #[test]
    fn move_selection_handles_all_navigation_keys_and_scroll_targets() {
        let mut m = GridMetrics {
            window_width: 1280.0,
            viewport_width: Some(1240.0),
            viewport_height: 450.0,
            scroll_y: 0.0,
            ..GridMetrics::default()
        };
        m.set_tile_target_width(280);
        assert_eq!(m.columns(), 4);
        assert_eq!(m.move_selection(None, 20, GridKey::Down), Some(0));
        assert_eq!(m.move_selection(None, 20, GridKey::End), Some(19));
        assert_eq!(m.move_selection(None, 0, GridKey::Right), None);

        assert_eq!(m.move_selection(Some(0), 20, GridKey::Right), Some(1));
        assert_eq!(m.move_selection(Some(1), 20, GridKey::Left), Some(0));
        assert_eq!(m.move_selection(Some(0), 20, GridKey::Down), Some(4));
        assert_eq!(m.move_selection(Some(4), 20, GridKey::Up), Some(0));
        assert_eq!(m.move_selection(Some(1), 20, GridKey::PageDown), Some(9));
        assert_eq!(m.move_selection(Some(9), 20, GridKey::PageUp), Some(1));
        assert_eq!(m.move_selection(Some(9), 20, GridKey::End), Some(19));
        assert_eq!(m.move_selection(Some(19), 20, GridKey::Home), Some(0));

        assert_eq!(m.scroll_target_for(2), None);
        assert!(m.scroll_target_for(16).is_some());
        let scrolled = GridMetrics {
            scroll_y: 300.0,
            ..m
        };
        assert_eq!(scrolled.scroll_target_for(0), Some(0.0));
    }
}
