use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::futures::SinkExt;
use iced::task::Handle;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::widget::{
    Id, Space, button, column, container, image as iced_image, mouse_area, row, scrollable, text,
};
use iced::{Alignment, Animation, Color, Element, Length, Size, Subscription, Task, Theme};
use wallora_core::domain::{
    BackdropMode, BrowseDefaults, CacheCapError, Category, CredentialStore,
    DEFAULT_CACHE_CAP_BYTES, HARD_MAX_CACHE_CAP_BYTES, MAX_TILE_TARGET_WIDTH_PX,
    MAX_UI_SCALE_PERCENT, MIN_TILE_TARGET_WIDTH_PX, MIN_UI_SCALE_PERCENT, ProxyConfig, Purity,
    PurityMask, QueryToken, SearchTerms, SecretString, SessionKind, SessionScope, Sorting, Thumbs,
    TopRange, UiPreferences, WALLHAVEN_SETTINGS_URL, Wallpaper, WallpaperId, validate_username,
};
use wallora_core::provider::client::PREVIEW_BYTE_LIMIT;
use wallora_core::provider::{Provider, ProviderError, WallhavenClient, WallhavenClientConfig};
use wallora_core::services::cache::{
    CacheConfig, CacheConnectivity, CacheError, CacheStats, CacheStore, CancelToken,
    NoopSessionCacheSink, SessionCacheSink,
};
use wallora_core::services::{
    ApplyOutcome, CollectionItemsRequest, CollectionListOutcome, CollectionListRequest,
    CollectionUnsupportedAction, CollectionsController, DetailUnsupportedAction,
    DiscoveryController, DiscoveryFilters, DiscoveryStatus, DiscoveryView, DownloadError,
    DownloadOutcome, DownloadRequest, FilePublisher, ImageGuard, ImageGuardError, ImagePipeline,
    ImagePipelineError, ImageRequest, ImageSource, NoticeLevel, OriginalDownloader,
    PREVIEW_MAX_PIXELS, PREVIEW_MAX_SIDE, PageRequest, ProfileTagUnsupportedAction, ScopedResponse,
    SessionManager, SessionNotice, SignInCommitOutcome, SignInError, SiteGapAction,
    TagLoadRequests, TagMetadataOutcome, TagMetadataRequest, TagMetadataStatus, TagPageController,
    UnsupportedFeature, UploaderController, fetch_account_refresh, fetch_collection_items,
    fetch_page, fetch_tag_metadata, fetch_user_collections, load_uncached, probe_sign_in,
    selectable_purity,
};
use wallora_core::storage::{AppPaths, SessionStorage, SqliteStore, StorageError};
use wallora_core::util::default_download_filename;
use wallora_windows::{WindowsCredentialStore, WindowsFilePublisher};

use crate::cache_host::CacheHost;
use crate::hud::{self, Expiry, HudLife, HudPhase, HudSource, HudTicket};
use crate::icons::{Icon, icon};
use crate::message::{BareShortcut, GalleryKind, Message, ProxyModeChoice, Route};
use crate::theme::{
    FONT_MEDIUM, FONT_SEMIBOLD, GlassAppearance, GlassInputs, font_for_size, glass, palette,
    pill_button_style, secondary_button_style, wallora_high_contrast_theme, wallora_theme,
};
use crate::views;
use crate::views::collections::COLLECTIONS_SIDEBAR_WIDTH;
use crate::views::detail::{DetailDownloadView, DetailPreviewView, DetailViewState};
use crate::views::search::{
    SearchFiltersDraft, SearchInputIds, format_ratios, format_resolutions, parse_atleast_input,
    parse_color_input, parse_ratios_input, parse_resolutions_input,
};
use crate::views::settings::{
    describe_cache_cap_error, format_cap_gb, format_size, parse_cache_cap_gb,
};
use crate::widgets::apple_chrome::{
    CAPTION_TARGET_SIZE, HudLevel, SegmentedItem, TrafficPlacement, apple_spring_easing,
    dynamic_island_hud, handoff_disclosure_row, segmented_control, sidebar_nav_item,
    toolbar_icon_button, toolbar_pill_button, traffic_lights, window_drag_bar,
    window_resize_handles, zoom_slider_pill,
};
use crate::widgets::focus::{ViewFrame, focusable_button_with_radius};
use crate::widgets::gallery_grid::{
    GridKey, GridMetrics, LayoutMetrics, SIDEBAR_WIDTH, ShellBreakpoint,
};
use crate::widgets::glass_shader::{self, GlassCtx, ambient_backdrop, glass_panel};
use crate::widgets::motion;
use crate::widgets::reveal::Reveal;
use crate::widgets::scroll_chain::{ScrollRequest, scroll_request};
use crate::widgets::spotlight::{
    SpotlightViewState, sheet_card, shortcut_help_overlay, spotlight_overlay,
};
use crate::widgets::thumbnail::{LoadedThumbnail, ThumbnailViewState, select_thumbnail_url};

const MAX_RESIDENT_THUMBNAILS: usize = 256;
/// Per-gallery cap on decoded thumbnail bytes kept resident (five galleries: 320 MiB worst case).
/// The count cap alone let large `orig`-size thumbnails grow memory without bound.
const MAX_RESIDENT_THUMBNAIL_BYTES: usize = 64 * 1024 * 1024;
const MAX_NAV_STACK: usize = 32;
/// A few recent outcomes keep a late detached save from replacing the selected tile's feedback.
const MAX_INSPECTOR_SAVE_RESULTS: usize = 8;
/// Uniform padding of the expanded sidebar column.
const SIDEBAR_PADDING: f32 = 12.0;
/// Inset of the sidebar title row inside its glass panel. Together with `FLOAT_INSET` it equals
/// `SIDEBAR_PADDING`, so the window controls sit at the native window position.
const SIDEBAR_TITLE_INSET: f32 = 2.0;
const UNIFIED_TITLEBAR_HEIGHT: f32 = 52.0;
/// Tile-width changes persist once the slider has been still this long.
const TILE_WIDTH_PERSIST_DELAY: Duration = Duration::from_millis(400);

/// A minimized Windows window reports a tiny client size (about 160x28), far below the 640x360
/// minimum a user can resize to.
fn size_is_minimized(size: Size) -> bool {
    size.width < 300.0 || size.height < 200.0
}

impl Drop for WalloraApp {
    /// Iced drops the application on every exit path (custom red button, native X, Alt+F4,
    /// taskbar close), so a tile width whose debounced persist has not fired is saved here.
    fn drop(&mut self) {
        if self.tile_width_unsaved {
            self.save_ui_prefs(self.ui_prefs.clone());
        }
    }
}

/// A transient HUD message with its own identity so expiry timers never hit a newer toast.
#[derive(Debug, Clone)]
struct Toast {
    life: HudLife,
    level: HudLevel,
    message: String,
}

/// Expiry state for the session's current notice. The notice text itself stays in the session.
struct NoticeHud {
    revision: u64,
    life: HudLife,
}

/// Direction a route change slides: -1 when it returns to the page the back stack pointed at,
/// +1 for everything else (deeper pages and sibling tabs).
fn route_direction(back_target: Option<&Route>, new_route: &Route) -> f32 {
    if back_target == Some(new_route) {
        -1.0
    } else {
        1.0
    }
}

fn hud_level_for(level: NoticeLevel) -> HudLevel {
    match level {
        NoticeLevel::Info => HudLevel::Info,
        NoticeLevel::Warning => HudLevel::Warning,
        NoticeLevel::Error => HudLevel::Error,
    }
}

fn hud_visible_for(level: HudLevel) -> Duration {
    match level {
        HudLevel::Info => hud::INFO_VISIBLE,
        HudLevel::Warning | HudLevel::Error => hud::ALERT_VISIBLE,
    }
}

/// A plain timer: it fires without animation frames, in any window state.
fn schedule_hud(ticket: HudTicket, delay: Duration) -> Task<Message> {
    // The sleep is created lazily inside the future so it binds to the runtime that polls it.
    Task::perform(async move { tokio::time::sleep(delay).await }, move |()| {
        Message::HudTimer(ticket)
    })
}

struct InFlight {
    id: u64,
    scope: SessionScope,
    handle: Handle,
}

#[derive(Clone)]
enum ThumbnailLoader {
    Cached(ImagePipeline<WallhavenClient>),
    Uncached {
        client: Arc<WallhavenClient>,
        guard: ImageGuard,
    },
}

impl ThumbnailLoader {
    fn from_runtime(
        client: Arc<WallhavenClient>,
        cache: Option<CacheStore>,
        guard: ImageGuard,
    ) -> Self {
        match cache {
            Some(store) => Self::Cached(ImagePipeline::new(client, store, guard)),
            None => Self::Uncached { client, guard },
        }
    }

    async fn load(
        &self,
        request: ImageRequest,
        cancel: CancelToken,
    ) -> Result<LoadedThumbnail, ImagePipelineError> {
        let loaded = match self {
            Self::Cached(pipeline) => pipeline.load(request, cancel).await?,
            Self::Uncached { client, guard } => {
                load_uncached(client.as_ref(), guard, request, cancel).await?
            }
        };
        let (width, height) = loaded.image.dimensions();
        let stale = loaded.stale;
        let source = loaded.source;
        // Move the decoded pixels into the texture handle instead of copying them.
        let rgba = loaded.image.into_rgba();
        Ok(LoadedThumbnail {
            handle: iced_image::Handle::from_rgba(width, height, rgba),
            stale,
            source,
        })
    }
}

struct InFlightPage {
    generation: u64,
    scope: SessionScope,
    page: u32,
    handle: Handle,
}

/// Allocates a process-unique id for each thumbnail request attempt.
fn next_thumbnail_attempt() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

enum ThumbnailEntry {
    InFlight {
        /// Unique per request, so a late completion of an earlier attempt for the same tile and
        /// generation can never be applied to (or cancel) its replacement.
        attempt: u64,
        generation: u64,
        scope: SessionScope,
        cancel: CancelToken,
        handle: Handle,
    },
    Loaded {
        handle: iced_image::Handle,
        stale: bool,
    },
    Failed {
        message: String,
    },
}

struct InFlightCollectionList {
    generation: u64,
    scope: SessionScope,
    handle: Handle,
}

struct InFlightTagMetadata {
    generation: u64,
    scope: SessionScope,
    tag_id: u64,
    handle: Handle,
}

fn reset_scroll_task(scrollable_id: &Id, metrics: &mut GridMetrics) -> Task<Message> {
    let was_scrolled = metrics.scroll_y > 0.0;
    metrics.scroll_y = 0.0;
    if was_scrolled {
        operation::scroll_to(
            scrollable_id.clone(),
            AbsoluteOffset {
                x: Some(0.0),
                y: Some(0.0),
            },
        )
    } else {
        Task::none()
    }
}

/// Hands a scroll request to the page's `ScrollChain` and wakes the UI so it starts next frame.
fn glide_page(id: Id, request: ScrollRequest) -> Task<Message> {
    iced::advanced::widget::operate(scroll_request(id, request))
        .discard()
        .chain(Task::done(Message::ScrollKick))
}

fn toggle_purity_mask(mut mask: PurityMask, purity: Purity) -> PurityMask {
    match purity {
        Purity::Sfw => mask.sfw = !mask.sfw,
        Purity::Sketchy => mask.sketchy = !mask.sketchy,
        Purity::Nsfw => mask.nsfw = !mask.nsfw,
    }
    mask
}

fn entry_thumbnail_state<'a>(
    thumbnails: &'a HashMap<WallpaperId, ThumbnailEntry>,
    id: &WallpaperId,
) -> ThumbnailViewState<'a> {
    match thumbnails.get(id) {
        Some(ThumbnailEntry::Loaded { handle, stale }) => ThumbnailViewState::Loaded {
            handle,
            stale: *stale,
        },
        Some(ThumbnailEntry::Failed { message }) => ThumbnailViewState::Failed {
            message: message.as_str(),
        },
        Some(ThumbnailEntry::InFlight { .. }) | None => ThumbnailViewState::Loading,
    }
}

fn abort_in_flight_thumbnails(thumbnails: &mut HashMap<WallpaperId, ThumbnailEntry>) {
    thumbnails.retain(|_, entry| match entry {
        ThumbnailEntry::InFlight { cancel, handle, .. } => {
            cancel.cancel();
            handle.abort();
            false
        }
        ThumbnailEntry::Loaded { .. } | ThumbnailEntry::Failed { .. } => true,
    });
}

fn evict_excess_loaded_thumbnails(
    thumbnails: &mut HashMap<WallpaperId, ThumbnailEntry>,
    items: &[Wallpaper],
    visible_range: &std::ops::Range<usize>,
) {
    let (mut loaded_count, mut loaded_bytes) = loaded_thumbnail_totals(thumbnails);
    let over_budget = |count: usize, bytes: usize| {
        count > MAX_RESIDENT_THUMBNAILS || bytes > MAX_RESIDENT_THUMBNAIL_BYTES
    };
    if !over_budget(loaded_count, loaded_bytes) {
        return;
    }

    let mid = (visible_range.start + visible_range.end) / 2;
    let mut candidates: Vec<(usize, WallpaperId)> = items
        .iter()
        .enumerate()
        .filter(|(idx, w)| {
            !visible_range.contains(idx)
                && matches!(thumbnails.get(&w.id), Some(ThumbnailEntry::Loaded { .. }))
        })
        .map(|(idx, w)| (idx.abs_diff(mid), w.id.clone()))
        .collect();
    candidates.sort_by_key(|a| std::cmp::Reverse(a.0));

    for (_, id) in candidates {
        if !over_budget(loaded_count, loaded_bytes) {
            break;
        }
        if let Some(ThumbnailEntry::Loaded { handle, .. }) = thumbnails.get(&id) {
            loaded_bytes = loaded_bytes.saturating_sub(thumbnail_resident_bytes(handle));
            thumbnails.remove(&id);
            loaded_count -= 1;
        }
    }
}

/// (count, decoded bytes) of the loaded thumbnails in `thumbnails`.
fn loaded_thumbnail_totals(thumbnails: &HashMap<WallpaperId, ThumbnailEntry>) -> (usize, usize) {
    thumbnails
        .values()
        .fold((0, 0), |(count, bytes), entry| match entry {
            ThumbnailEntry::Loaded { handle, .. } => {
                (count + 1, bytes + thumbnail_resident_bytes(handle))
            }
            _ => (count, bytes),
        })
}

/// Decoded RGBA bytes a resident thumbnail texture holds.
fn thumbnail_resident_bytes(handle: &iced_image::Handle) -> usize {
    match handle {
        iced_image::Handle::Rgba { pixels, .. } => pixels.len(),
        _ => 0,
    }
}

struct ThumbnailSyncTarget<'a> {
    kind: GalleryKind,
    items: &'a [Wallpaper],
    generation: u64,
    scope: SessionScope,
    metrics: &'a GridMetrics,
    thumbnails: &'a mut HashMap<WallpaperId, ThumbnailEntry>,
}

fn sync_gallery_visible_thumbnails(
    target: ThumbnailSyncTarget<'_>,
    loader: &ThumbnailLoader,
    thumb_size: &str,
) -> Task<Message> {
    let ThumbnailSyncTarget {
        kind,
        items,
        generation,
        scope,
        metrics,
        thumbnails,
    } = target;
    if items.is_empty() {
        abort_in_flight_thumbnails(thumbnails);
        return Task::none();
    }

    let visible_range = metrics.visible_item_range(items.len());
    let visible_ids: HashSet<WallpaperId> = items[visible_range.clone()]
        .iter()
        .map(|w| w.id.clone())
        .collect();

    // Cancel and remove any in-flight thumbnails outside the visible + overscan window or
    // belonging to an older scope/generation.
    thumbnails.retain(|id, entry| match entry {
        ThumbnailEntry::InFlight {
            generation: g,
            scope: s,
            cancel,
            handle,
            ..
        } if *g != generation || *s != scope || !visible_ids.contains(id) => {
            cancel.cancel();
            handle.abort();
            false
        }
        _ => true,
    });

    evict_excess_loaded_thumbnails(thumbnails, items, &visible_range);

    let mut tasks = Vec::new();
    for wallpaper in &items[visible_range] {
        if thumbnails.contains_key(&wallpaper.id) {
            continue;
        }
        let raw_url = select_thumbnail_url(&wallpaper.thumbs, thumb_size);
        let request = match ImageRequest::thumbnail_url(raw_url, scope.clone()) {
            Ok(req) => req,
            Err(err) => {
                thumbnails.insert(
                    wallpaper.id.clone(),
                    ThumbnailEntry::Failed {
                        message: thumbnail_error_message(&err),
                    },
                );
                continue;
            }
        };

        let cancel = CancelToken::new();
        let cancel_for_task = cancel.clone();
        let loader = loader.clone();
        let id = wallpaper.id.clone();
        let msg_id = id.clone();
        let msg_scope = scope.clone();

        let attempt = next_thumbnail_attempt();
        let (task, handle) = Task::perform(
            async move { loader.load(request, cancel_for_task).await },
            move |result| Message::ThumbnailLoaded {
                kind,
                attempt,
                generation,
                scope: msg_scope,
                id: msg_id,
                result,
            },
        )
        .abortable();

        thumbnails.insert(
            id,
            ThumbnailEntry::InFlight {
                attempt,
                generation,
                scope: scope.clone(),
                cancel,
                handle: handle.abort_on_drop(),
            },
        );
        tasks.push(task);
    }

    Task::batch(tasks)
}

enum ThumbnailApplyEffect {
    Ignored,
    Loaded(ImageSource),
    CancelledOrScopeChanged,
    Failed(ImagePipelineError),
}

fn mark_thumbnails_stale(thumbnails: &mut HashMap<WallpaperId, ThumbnailEntry>, offline: bool) {
    for entry in thumbnails.values_mut() {
        if let ThumbnailEntry::Loaded { stale, .. } = entry {
            *stale = offline;
        }
    }
}

fn cancel_in_flight_for_warm_refresh(
    page_in_flight: &mut Option<InFlightPage>,
    thumbnails: &mut HashMap<WallpaperId, ThumbnailEntry>,
) {
    if let Some(op) = page_in_flight.take() {
        op.handle.abort();
    }
    abort_in_flight_thumbnails(thumbnails);
}

fn prune_thumbnails_to_items(
    thumbnails: &mut HashMap<WallpaperId, ThumbnailEntry>,
    items: &[Wallpaper],
) {
    let keep: HashSet<&WallpaperId> = items.iter().map(|w| &w.id).collect();
    thumbnails.retain(|id, entry| {
        if keep.contains(id) {
            return true;
        }
        if let ThumbnailEntry::InFlight { cancel, handle, .. } = entry {
            cancel.cancel();
            handle.abort();
        }
        false
    });
}

struct ThumbnailDelivery {
    attempt: u64,
    generation: u64,
    scope: SessionScope,
    id: WallpaperId,
    offline: bool,
    result: Result<LoadedThumbnail, ImagePipelineError>,
}

fn apply_thumbnail_loaded(
    current_scope: &SessionScope,
    target_generation: u64,
    delivery: ThumbnailDelivery,
    thumbnails: &mut HashMap<WallpaperId, ThumbnailEntry>,
) -> ThumbnailApplyEffect {
    let ThumbnailDelivery {
        attempt,
        generation,
        scope,
        id,
        offline,
        result,
    } = delivery;
    if &scope != current_scope || generation != target_generation {
        return ThumbnailApplyEffect::Ignored;
    }
    let matches_in_flight = matches!(
        thumbnails.get(&id),
        Some(ThumbnailEntry::InFlight {
            attempt: a,
            generation: g,
            scope: s,
            ..
        }) if *a == attempt && *g == generation && *s == scope
    );
    if !matches_in_flight {
        return ThumbnailApplyEffect::Ignored;
    }
    match result {
        Ok(loaded) => {
            let source = loaded.source;
            thumbnails.insert(
                id,
                ThumbnailEntry::Loaded {
                    handle: loaded.handle,
                    stale: loaded.stale || offline,
                },
            );
            ThumbnailApplyEffect::Loaded(source)
        }
        Err(ImagePipelineError::Cancelled | ImagePipelineError::ScopeChanged) => {
            thumbnails.remove(&id);
            ThumbnailApplyEffect::CancelledOrScopeChanged
        }
        Err(err) => {
            thumbnails.insert(
                id,
                ThumbnailEntry::Failed {
                    message: thumbnail_error_message(&err),
                },
            );
            ThumbnailApplyEffect::Failed(err)
        }
    }
}

struct GalleryState {
    kind: GalleryKind,
    controller: DiscoveryController,
    scrollable_id: Id,
    focus_id: Id,
    retry_focus_id: Id,
    metrics: GridMetrics,
    selected: Option<usize>,
    selected_id: Option<WallpaperId>,
    page_in_flight: Option<InFlightPage>,
    thumbnails: HashMap<WallpaperId, ThumbnailEntry>,
}

impl GalleryState {
    fn new(kind: GalleryKind, controller: DiscoveryController) -> Self {
        Self {
            kind,
            controller,
            scrollable_id: Id::unique(),
            focus_id: Id::unique(),
            retry_focus_id: Id::unique(),
            metrics: GridMetrics::default(),
            selected: None,
            selected_id: None,
            page_in_flight: None,
            thumbnails: HashMap::new(),
        }
    }

    fn thumbnail_state(&self, id: &WallpaperId) -> ThumbnailViewState<'_> {
        entry_thumbnail_state(&self.thumbnails, id)
    }

    fn cancel_in_flight_thumbnails(&mut self) {
        abort_in_flight_thumbnails(&mut self.thumbnails);
    }

    fn clear_all_work(&mut self) {
        if let Some(op) = self.page_in_flight.take() {
            op.handle.abort();
        }
        self.cancel_in_flight_thumbnails();
        self.thumbnails.clear();
        self.selected = None;
        self.selected_id = None;
    }

    fn prepare_warm_refresh(&mut self) {
        cancel_in_flight_for_warm_refresh(&mut self.page_in_flight, &mut self.thumbnails);
    }

    fn clear_for_reload(&mut self) -> Task<Message> {
        self.clear_all_work();
        let was_scrolled = self.metrics.scroll_y > 0.0;
        self.metrics.scroll_y = 0.0;
        if was_scrolled {
            operation::scroll_to(
                self.scrollable_id.clone(),
                AbsoluteOffset {
                    x: Some(0.0),
                    y: Some(0.0),
                },
            )
        } else {
            Task::none()
        }
    }

    fn reset_for_scope(
        &mut self,
        scope: SessionScope,
        view: DiscoveryView,
        filters: DiscoveryFilters,
        clear_terms: bool,
    ) {
        self.clear_all_work();
        self.metrics.scroll_y = 0.0;
        self.controller
            .reset_for_scope(scope, view, filters, clear_terms);
    }

    fn sync_visible_thumbnails(
        &mut self,
        loader: &ThumbnailLoader,
        thumb_size: &str,
    ) -> Task<Message> {
        let generation = self.controller.generation();
        let scope = self.controller.scope().clone();
        sync_gallery_visible_thumbnails(
            ThumbnailSyncTarget {
                kind: self.kind,
                items: self.controller.items(),
                generation,
                scope,
                metrics: &self.metrics,
                thumbnails: &mut self.thumbnails,
            },
            loader,
            thumb_size,
        )
    }
}

struct CollectionsState {
    controller: CollectionsController,
    scrollable_id: Id,
    focus_id: Id,
    retry_focus_id: Id,
    metrics: GridMetrics,
    selected: Option<usize>,
    selected_id: Option<WallpaperId>,
    list_in_flight: Option<InFlightCollectionList>,
    page_in_flight: Option<InFlightPage>,
    thumbnails: HashMap<WallpaperId, ThumbnailEntry>,
}

impl CollectionsState {
    fn new(controller: CollectionsController) -> Self {
        let mut metrics = GridMetrics::default();
        let layout = LayoutMetrics::default();
        metrics.set_layout_with_compact(
            layout.window_width,
            layout.gallery_avail_width(true, COLLECTIONS_SIDEBAR_WIDTH, true),
            layout.gallery_avail_height(),
            layout.compact_height,
        );
        Self {
            controller,
            scrollable_id: Id::unique(),
            focus_id: Id::unique(),
            retry_focus_id: Id::unique(),
            metrics,
            selected: None,
            selected_id: None,
            list_in_flight: None,
            page_in_flight: None,
            thumbnails: HashMap::new(),
        }
    }

    fn thumbnail_state(&self, id: &WallpaperId) -> ThumbnailViewState<'_> {
        entry_thumbnail_state(&self.thumbnails, id)
    }

    fn cancel_in_flight_thumbnails(&mut self) {
        abort_in_flight_thumbnails(&mut self.thumbnails);
    }

    fn clear_items_work(&mut self) {
        if let Some(op) = self.page_in_flight.take() {
            op.handle.abort();
        }
        self.cancel_in_flight_thumbnails();
        self.thumbnails.clear();
        self.selected = None;
        self.selected_id = None;
        self.metrics.scroll_y = 0.0;
    }

    fn clear_items_for_reload(&mut self) -> Task<Message> {
        let was_scrolled = self.metrics.scroll_y > 0.0;
        self.clear_items_work();
        if was_scrolled {
            operation::scroll_to(
                self.scrollable_id.clone(),
                AbsoluteOffset {
                    x: Some(0.0),
                    y: Some(0.0),
                },
            )
        } else {
            Task::none()
        }
    }

    fn clear_all_work(&mut self) {
        if let Some(op) = self.list_in_flight.take() {
            op.handle.abort();
        }
        self.clear_items_work();
    }

    fn prepare_items_warm_refresh(&mut self) {
        cancel_in_flight_for_warm_refresh(&mut self.page_in_flight, &mut self.thumbnails);
    }

    fn sync_visible_thumbnails(
        &mut self,
        loader: &ThumbnailLoader,
        thumb_size: &str,
    ) -> Task<Message> {
        let generation = self.controller.items_generation();
        let scope = self.controller.scope().clone();
        sync_gallery_visible_thumbnails(
            ThumbnailSyncTarget {
                kind: GalleryKind::Collections,
                items: self.controller.items(),
                generation,
                scope,
                metrics: &self.metrics,
                thumbnails: &mut self.thumbnails,
            },
            loader,
            thumb_size,
        )
    }
}

struct TagState {
    controller: TagPageController,
    scrollable_id: Id,
    focus_id: Id,
    retry_focus_id: Id,
    metrics: GridMetrics,
    selected: Option<usize>,
    selected_id: Option<WallpaperId>,
    metadata_in_flight: Option<InFlightTagMetadata>,
    page_in_flight: Option<InFlightPage>,
    thumbnails: HashMap<WallpaperId, ThumbnailEntry>,
}

impl TagState {
    fn new(controller: TagPageController) -> Self {
        Self {
            controller,
            scrollable_id: Id::unique(),
            focus_id: Id::unique(),
            retry_focus_id: Id::unique(),
            metrics: GridMetrics::default(),
            selected: None,
            selected_id: None,
            metadata_in_flight: None,
            page_in_flight: None,
            thumbnails: HashMap::new(),
        }
    }

    fn thumbnail_state(&self, id: &WallpaperId) -> ThumbnailViewState<'_> {
        entry_thumbnail_state(&self.thumbnails, id)
    }

    fn cancel_in_flight_thumbnails(&mut self) {
        abort_in_flight_thumbnails(&mut self.thumbnails);
    }

    fn clear_items_work(&mut self) {
        if let Some(op) = self.page_in_flight.take() {
            op.handle.abort();
        }
        self.cancel_in_flight_thumbnails();
        self.thumbnails.clear();
        self.selected = None;
        self.selected_id = None;
    }

    fn clear_items_for_reload(&mut self) -> Task<Message> {
        self.clear_items_work();
        reset_scroll_task(&self.scrollable_id, &mut self.metrics)
    }

    fn clear_all_work(&mut self) {
        if let Some(op) = self.metadata_in_flight.take() {
            op.handle.abort();
        }
        self.clear_items_work();
        self.metrics.scroll_y = 0.0;
    }

    fn prepare_items_warm_refresh(&mut self) {
        cancel_in_flight_for_warm_refresh(&mut self.page_in_flight, &mut self.thumbnails);
    }

    fn sync_visible_thumbnails(
        &mut self,
        loader: &ThumbnailLoader,
        thumb_size: &str,
    ) -> Task<Message> {
        let generation = self.controller.items_generation();
        let scope = self.controller.scope().clone();
        sync_gallery_visible_thumbnails(
            ThumbnailSyncTarget {
                kind: GalleryKind::Tag,
                items: self.controller.items(),
                generation,
                scope,
                metrics: &self.metrics,
                thumbnails: &mut self.thumbnails,
            },
            loader,
            thumb_size,
        )
    }
}

struct UploaderState {
    controller: UploaderController,
    scrollable_id: Id,
    focus_id: Id,
    retry_focus_id: Id,
    metrics: GridMetrics,
    selected: Option<usize>,
    selected_id: Option<WallpaperId>,
    page_in_flight: Option<InFlightPage>,
    thumbnails: HashMap<WallpaperId, ThumbnailEntry>,
}

impl UploaderState {
    fn new(controller: UploaderController) -> Self {
        Self {
            controller,
            scrollable_id: Id::unique(),
            focus_id: Id::unique(),
            retry_focus_id: Id::unique(),
            metrics: GridMetrics::default(),
            selected: None,
            selected_id: None,
            page_in_flight: None,
            thumbnails: HashMap::new(),
        }
    }

    fn thumbnail_state(&self, id: &WallpaperId) -> ThumbnailViewState<'_> {
        entry_thumbnail_state(&self.thumbnails, id)
    }

    fn cancel_in_flight_thumbnails(&mut self) {
        abort_in_flight_thumbnails(&mut self.thumbnails);
    }

    fn clear_all_work(&mut self) {
        if let Some(op) = self.page_in_flight.take() {
            op.handle.abort();
        }
        self.cancel_in_flight_thumbnails();
        self.thumbnails.clear();
        self.selected = None;
        self.selected_id = None;
        self.metrics.scroll_y = 0.0;
    }

    fn prepare_warm_refresh(&mut self) {
        cancel_in_flight_for_warm_refresh(&mut self.page_in_flight, &mut self.thumbnails);
    }

    fn clear_for_reload(&mut self) -> Task<Message> {
        if let Some(op) = self.page_in_flight.take() {
            op.handle.abort();
        }
        self.cancel_in_flight_thumbnails();
        self.thumbnails.clear();
        self.selected = None;
        self.selected_id = None;
        reset_scroll_task(&self.scrollable_id, &mut self.metrics)
    }

    fn sync_visible_thumbnails(
        &mut self,
        loader: &ThumbnailLoader,
        thumb_size: &str,
    ) -> Task<Message> {
        let generation = self.controller.generation();
        let scope = self.controller.scope().clone();
        sync_gallery_visible_thumbnails(
            ThumbnailSyncTarget {
                kind: GalleryKind::Uploader,
                items: self.controller.items(),
                generation,
                scope,
                metrics: &self.metrics,
                thumbnails: &mut self.thumbnails,
            },
            loader,
            thumb_size,
        )
    }
}

fn thumbnail_error_message(error: &ImagePipelineError) -> String {
    match error {
        ImagePipelineError::Provider(err) => err.user_message(),
        ImagePipelineError::Decode(_) => "Invalid or oversized thumbnail".to_string(),
        ImagePipelineError::Cache(err) => format!("Cache error: {err}"),
        ImagePipelineError::Cancelled | ImagePipelineError::ScopeChanged => error.to_string(),
    }
}

/// PageUp/PageDown/Home/End as a page scroll request.
fn page_scroll_key(key: iced::keyboard::key::Named) -> Option<ScrollRequest> {
    use iced::keyboard::key::Named;
    match key {
        Named::PageDown => Some(ScrollRequest::Pages(1.0)),
        Named::PageUp => Some(ScrollRequest::Pages(-1.0)),
        Named::Home => Some(ScrollRequest::Top),
        Named::End => Some(ScrollRequest::Bottom),
        _ => None,
    }
}

fn app_keyboard_event(
    event: iced::Event,
    status: iced::event::Status,
    window: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Window(iced::window::Event::Rescaled(_)) => {
            Some(Message::WindowRescaled(window))
        }
        iced::Event::Window(iced::window::Event::Focused) => Some(Message::WindowActivated(true)),
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_)) => Some(Message::HudFocusRecheck),
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Named(named),
            modifiers,
            ..
        }) if status != iced::event::Status::Captured
            && modifiers.is_empty()
            && let Some(request) = page_scroll_key(named) =>
        {
            Some(Message::PageScrollKey(request))
        }
        iced::Event::Window(iced::window::Event::Unfocused) => {
            Some(Message::WindowActivated(false))
        }
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. }) => {
            if matches!(
                &key,
                iced::keyboard::Key::Named(iced::keyboard::key::Named::Tab)
            ) && !modifiers.control()
                && !modifiers.alt()
                && !modifiers.logo()
            {
                return Some(if modifiers.shift() {
                    Message::FocusPrevious
                } else {
                    Message::FocusNext
                });
            }

            if !modifiers.control()
                && !modifiers.alt()
                && !modifiers.logo()
                && key == iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape)
            {
                return Some(Message::EscapePressed {
                    captured: status == iced::event::Status::Captured,
                });
            }

            if status == iced::event::Status::Captured {
                return None;
            }

            if modifiers.command() && !modifiers.alt() {
                if matches!(&key, iced::keyboard::Key::Character(ch) if ch.eq_ignore_ascii_case("f"))
                {
                    return Some(Message::FocusSearchShortcut);
                }
                if matches!(&key, iced::keyboard::Key::Character(ch) if ch.eq_ignore_ascii_case("k"))
                {
                    return Some(Message::OpenSpotlight);
                }
                if matches!(&key, iced::keyboard::Key::Character(ch) if ch == "=" || ch == "+") {
                    return Some(Message::AdjustUiScalePercent(10));
                }
                if matches!(&key, iced::keyboard::Key::Character(ch) if ch == "-" || ch == "_") {
                    return Some(Message::AdjustUiScalePercent(-10));
                }
                if matches!(&key, iced::keyboard::Key::Character(ch) if ch == "0") {
                    return Some(Message::ResetUiScale);
                }
                if matches!(&key, iced::keyboard::Key::Character(ch) if ch == "\\") {
                    return Some(Message::ToggleSidebar);
                }
            }

            if !modifiers.control() && !modifiers.alt() && !modifiers.logo() {
                if matches!(&key, iced::keyboard::Key::Character(ch) if ch == "?") {
                    return Some(Message::BareShortcut(BareShortcut::Help));
                }
                if matches!(&key, iced::keyboard::Key::Character(ch) if ch.eq_ignore_ascii_case("i"))
                {
                    return Some(Message::InspectorShortcut);
                }
                if key == iced::keyboard::Key::Named(iced::keyboard::key::Named::Space) {
                    return Some(Message::BareShortcut(BareShortcut::QuickLook));
                }
                if matches!(&key, iced::keyboard::Key::Character(ch) if ch == "[") {
                    return Some(Message::BareShortcut(BareShortcut::StepPrev));
                }
                if matches!(&key, iced::keyboard::Key::Character(ch) if ch == "]") {
                    return Some(Message::BareShortcut(BareShortcut::StepNext));
                }
                if matches!(&key, iced::keyboard::Key::Character(ch) if ch.eq_ignore_ascii_case("z"))
                {
                    return Some(Message::BareShortcut(BareShortcut::ActualPixels));
                }
                return GridKey::from_iced_key(&key).map(Message::RuntimeGalleryKey);
            }
            None
        }
        _ => None,
    }
}

enum DetailMetadataState {
    Loading {
        summary: Option<Wallpaper>,
        op_id: u64,
        handle: Handle,
    },
    Loaded(Box<Wallpaper>),
    Failed {
        summary: Option<Wallpaper>,
        error: ProviderError,
    },
}

enum DetailPreviewState {
    Idle,
    Loading {
        op_id: u64,
        scope: SessionScope,
        fallback_used: bool,
        cancel: CancelToken,
        handle: Handle,
    },
    Loaded {
        handle: iced_image::Handle,
        stale: bool,
        fallback_used: bool,
    },
    Failed {
        message: String,
    },
}

enum DetailDownloadState {
    Idle,
    PickingLocation {
        op_id: u64,
        scope: SessionScope,
        handle: Handle,
    },
    Downloading {
        op_id: u64,
        scope: SessionScope,
        target: PathBuf,
        bytes_written: u64,
        total_bytes: Option<u64>,
        cancel: CancelToken,
        handle: Handle,
    },
    Saved {
        path: PathBuf,
        bytes_written: u64,
        collision_renamed: bool,
    },
    Failed {
        message: String,
        part_path: Option<PathBuf>,
    },
}

impl DetailDownloadState {
    fn view(&self) -> DetailDownloadView<'_> {
        match self {
            Self::Idle => DetailDownloadView::Idle,
            Self::PickingLocation { .. } => DetailDownloadView::PickingLocation,
            Self::Downloading {
                target,
                bytes_written,
                total_bytes,
                ..
            } => DetailDownloadView::Downloading {
                target,
                bytes_written: *bytes_written,
                total_bytes: *total_bytes,
            },
            Self::Saved {
                path,
                bytes_written,
                collision_renamed,
            } => DetailDownloadView::Saved {
                path,
                bytes_written: *bytes_written,
                collision_renamed: *collision_renamed,
            },
            Self::Failed { message, part_path } => DetailDownloadView::Failed {
                message,
                part_path: part_path.as_deref(),
            },
        }
    }
}

/// A "Save original" that kept running after its Detail view closed.
struct BackgroundSave {
    op_id: u64,
    scope: SessionScope,
    id: WallpaperId,
    target: PathBuf,
    bytes_written: u64,
    total_bytes: Option<u64>,
    cancel: CancelToken,
    /// Keeps the download task alive; dropping it aborts the task.
    _handle: Handle,
}

struct DetailState {
    wallpaper_id: WallpaperId,
    return_to: GalleryKind,
    metadata: DetailMetadataState,
    preview: DetailPreviewState,
    blurred_backdrop: Option<iced_image::Handle>,
    blur_handle: Option<Handle>,
    download: DetailDownloadState,
    copy_feedback: Option<String>,
}

impl DetailState {
    fn wallpaper(&self) -> Option<&Wallpaper> {
        match &self.metadata {
            DetailMetadataState::Loaded(wallpaper) => Some(wallpaper),
            DetailMetadataState::Loading { summary, .. }
            | DetailMetadataState::Failed { summary, .. } => summary.as_ref(),
        }
    }

    fn full_wallpaper(&self) -> Option<&Wallpaper> {
        match &self.metadata {
            DetailMetadataState::Loaded(wallpaper) => Some(wallpaper),
            _ => None,
        }
    }

    fn cancel_preview(&mut self) {
        if let DetailPreviewState::Loading { cancel, handle, .. } = &self.preview {
            cancel.cancel();
            handle.abort();
        }
        if let Some(handle) = self.blur_handle.take() {
            handle.abort();
        }
        self.preview = DetailPreviewState::Idle;
    }

    fn cancel_all(&mut self) {
        if let DetailMetadataState::Loading { handle, .. } = &self.metadata {
            handle.abort();
        }
        self.cancel_preview();
        match &self.download {
            DetailDownloadState::PickingLocation { handle, .. } => handle.abort(),
            DetailDownloadState::Downloading { cancel, handle, .. } => {
                cancel.cancel();
                handle.abort();
            }
            DetailDownloadState::Idle
            | DetailDownloadState::Saved { .. }
            | DetailDownloadState::Failed { .. } => {}
        }
        self.download = DetailDownloadState::Idle;
    }
}

fn preview_exceeds_budget(wallpaper: &Wallpaper) -> bool {
    let pixels = u64::from(wallpaper.dimension_x).saturating_mul(u64::from(wallpaper.dimension_y));
    wallpaper.file_size > PREVIEW_BYTE_LIMIT as u64
        || wallpaper.dimension_x > PREVIEW_MAX_SIDE
        || wallpaper.dimension_y > PREVIEW_MAX_SIDE
        || pixels > PREVIEW_MAX_PIXELS
}

fn is_preview_budget_error(error: &ImagePipelineError) -> bool {
    matches!(
        error,
        ImagePipelineError::Provider(ProviderError::ImageTooLarge { .. })
            | ImagePipelineError::Decode(
                ImageGuardError::EncodedTooLarge { .. }
                    | ImageGuardError::DimensionsExceeded { .. }
                    | ImageGuardError::MegapixelsExceeded { .. }
                    | ImageGuardError::DecodedBudgetExceeded { .. }
            )
    )
}

fn select_fallback_preview_url(thumbs: &Thumbs) -> &str {
    if !thumbs.original.is_empty() {
        thumbs.original.as_str()
    } else if !thumbs.large.is_empty() {
        thumbs.large.as_str()
    } else {
        thumbs.small.as_str()
    }
}

/// Opens the native Save dialog owned by the app window, so it stays modal to Wallora and
/// cannot slip behind it. Falls back to an unowned dialog before the window id is known.
fn pick_download_destination(
    default_name: String,
    window: Option<iced::window::Id>,
) -> Task<Option<PathBuf>> {
    let to_path = |handle: Option<rfd::FileHandle>| handle.map(|h| h.path().to_path_buf());
    match window {
        Some(id) => iced::window::run(id, move |parent| {
            rfd::AsyncFileDialog::new()
                .set_title("Save original wallpaper")
                .set_file_name(default_name)
                .set_parent(parent)
                .save_file()
        })
        .then(move |dialog| Task::perform(dialog, to_path)),
        None => Task::perform(
            rfd::AsyncFileDialog::new()
                .set_title("Save original wallpaper")
                .set_file_name(default_name)
                .save_file(),
            to_path,
        ),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SimilarityContext {
    wallpaper_id: WallpaperId,
    scope: SessionScope,
    generation: u64,
    denied: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveOverlay {
    CompactMenu,
    SearchFilters,
    Spotlight,
    ShortcutHelp,
    WallhavenHub,
}

#[derive(Debug, Clone)]
struct HeaderFocusIds {
    home: Id,
    search: Id,
    collections: Id,
    account: Id,
    settings: Id,
    compact_menu_button: Id,
    compact_menu_settings: Id,
    compact_menu_close: Id,
    sidebar_toggle: Id,
    inspector_toggle: Id,
    spotlight_button: Id,
    shortcut_help_button: Id,
    tile_fit_toggle: Id,
    wallhaven_hub_button: Id,
    hud_dismiss: Id,
    toast_dismiss: Id,
}

impl HeaderFocusIds {
    fn new() -> Self {
        Self {
            home: Id::unique(),
            search: Id::unique(),
            collections: Id::unique(),
            account: Id::unique(),
            settings: Id::unique(),
            compact_menu_button: Id::unique(),
            compact_menu_settings: Id::unique(),
            compact_menu_close: Id::unique(),
            sidebar_toggle: Id::unique(),
            inspector_toggle: Id::unique(),
            spotlight_button: Id::unique(),
            shortcut_help_button: Id::unique(),
            tile_fit_toggle: Id::unique(),
            wallhaven_hub_button: Id::unique(),
            hud_dismiss: Id::unique(),
            toast_dismiss: Id::unique(),
        }
    }
}

fn ellipsize_username(username: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    if username.chars().count() > max_chars {
        let prefix: String = username.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{prefix}…")
    } else {
        username.to_string()
    }
}

pub struct WalloraApp {
    route: Route,
    nav_stack: Vec<Route>,
    /// Bumped on every route change so the page can slide in once; see `widgets::reveal`.
    route_epoch: u64,
    /// +1 when the last route change went deeper, -1 when it went back.
    route_dir: f32,
    paths: AppPaths,
    client: Arc<WallhavenClient>,
    session: SessionManager,
    connectivity: CacheConnectivity,
    layout: LayoutMetrics,
    active_overlay: Option<ActiveOverlay>,
    overlay_trigger_focus_id: Option<Id>,
    header_ids: HeaderFocusIds,
    username_input: String,
    api_key_input: SecretString,
    sign_in_error: Option<String>,
    next_op_id: u64,
    sign_in_in_flight: Option<InFlight>,
    refresh_in_flight: Option<InFlight>,
    proxy_mode: ProxyModeChoice,
    proxy_url_input: String,
    proxy_feedback: Option<(bool, String)>,
    cache: Option<CacheStore>,
    image_guard: ImageGuard,
    thumbnail_loader: ThumbnailLoader,
    file_publisher: Arc<dyn FilePublisher>,
    cache_cap_input: String,
    cache_cap_feedback: Option<(bool, String)>,
    cache_cap_in_flight: Option<u64>,
    cache_stats: Option<CacheStats>,
    launch_browser: fn(&str) -> Result<(), String>,
    home: GalleryState,
    home_toplist_range: TopRange,
    home_site_gaps_expanded: bool,
    /// Route whose compact-height options drawer is open; any other route shows it closed.
    compact_options_for: Option<Route>,
    search: GalleryState,
    search_query_input: String,
    search_atleast_input: String,
    search_resolutions_input: String,
    search_ratios_input: String,
    search_colors_input: String,
    search_filter_error: Option<String>,
    search_filters_draft: Option<SearchFiltersDraft>,
    search_filters_expanded: bool,
    search_filters_button_id: Id,
    search_button_id: Id,
    search_clear_button_id: Id,
    search_filters_apply_focus_id: Id,
    search_filters_clear_focus_id: Id,
    search_filters_cancel_focus_id: Id,
    search_filters_close_focus_id: Id,
    search_clear_filters_focus_id: Id,
    search_input_ids: SearchInputIds,
    similarity_context: Option<SimilarityContext>,
    collections: CollectionsState,
    collections_username_input: String,
    collections_username_input_id: Id,
    collections_username_error: Option<String>,
    tag: TagState,
    uploader: UploaderState,
    detail: Option<DetailState>,
    detail_back_focus_id: Id,
    detail_save_focus_id: Id,
    ui_prefs: UiPreferences,
    vibrancy_active: bool,
    system_reduced_motion: bool,
    /// Windows "Transparency effects" switch; off forces frosted surfaces.
    system_transparency: bool,
    system_high_contrast: bool,
    /// `WALLORA_GLASS_OFF` kill switch: frosted surfaces, no lensing.
    glass_off: bool,
    settings_active_section: &'static str,
    sidebar_collapsed: bool,
    sidebar_slide: Option<motion::Transition>,
    window_id: Option<iced::window::Id>,
    window_maximized: bool,
    traffic_lights_hovered: bool,
    snap_layout: wallora_windows::SnapLayout,
    window_active: bool,
    /// The window is minimized (winit reports a tiny resize and no focus loss for some
    /// external minimize paths), so hover motion must not keep requesting frames.
    window_minimized: bool,
    /// Bumped on every live tile-width change; only the latest schedules a persist.
    tile_width_persist_gen: u64,
    /// Windows DPI scale of the monitor hosting the window (1.0 = 96 DPI).
    os_scale_factor: f32,
    /// A live tile width has not been written to storage yet.
    tile_width_unsaved: bool,
    hovered_tile: Option<(GalleryKind, usize)>,
    hover_anim: Animation<bool>,
    hover_anim_now: Instant,
    spotlight_query: String,
    spotlight_input_id: Id,
    spotlight_close_id: Id,
    shortcut_help_close_id: Id,
    wallhaven_hub_close_id: Id,
    toast: Option<Toast>,
    notice_hud: Option<NoticeHud>,
    next_toast_id: u64,
    toast_now: Instant,
    detail_actual_pixels: bool,
    detail_web_tools_expanded: bool,
    inspector_cache: HashMap<WallpaperId, Wallpaper>,
    inspector_in_flight: Option<(WallpaperId, InFlight)>,
    /// Last Inspector metadata failure, scoped to the wallpaper it was for.
    inspector_error: Option<(WallpaperId, String)>,
    /// At most one terminal result per wallpaper, cleared with session metadata.
    inspector_save_results: Vec<(WallpaperId, DetailDownloadState)>,
    /// Saves that continue after their Detail view closed.
    background_saves: Vec<BackgroundSave>,
}

fn cache_open_warning(error: &CacheError) -> &'static str {
    match error {
        CacheError::Locked => {
            "Another Wallora window is using the image cache, so images will not be cached in this window."
        }
        _ => "The image cache could not be opened, so images will not be cached in this window.",
    }
}

fn toggle_comma_token(raw: &str, token: &str) -> String {
    let mut parts: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(ToString::to_string)
        .collect();
    if let Some(pos) = parts
        .iter()
        .position(|part| part.eq_ignore_ascii_case(token))
    {
        parts.remove(pos);
    } else {
        parts.push(token.to_string());
    }
    parts.join(", ")
}

fn remove_comma_token(raw: &str, token: &str) -> String {
    raw.split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty() && !part.eq_ignore_ascii_case(token))
        .collect::<Vec<_>>()
        .join(", ")
}

fn build_blurred_backdrop(handle: &iced_image::Handle) -> Option<iced_image::Handle> {
    let rgba = match handle {
        iced_image::Handle::Path(_, path) => image::open(path).ok()?.to_rgba8(),
        iced_image::Handle::Bytes(_, bytes) => image::load_from_memory(bytes).ok()?.to_rgba8(),
        iced_image::Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } => image::RgbaImage::from_raw(*width, *height, pixels.to_vec())?,
    };
    let tiny = image::imageops::resize(&rgba, 128, 72, image::imageops::FilterType::Triangle);
    let blurred = image::imageops::fast_blur(&tiny, 14.0);
    Some(iced_image::Handle::from_rgba(128, 72, blurred.into_raw()))
}

impl WalloraApp {
    pub fn boot(paths: AppPaths, cache_host: Option<Arc<CacheHost>>) -> (Self, Task<Message>) {
        let mut startup_warnings: Vec<&'static str> = Vec::new();
        let storage: Arc<dyn SessionStorage> = match SqliteStore::open(&paths.db_path()) {
            Ok(db) => Arc::new(db),
            Err(err) => {
                tracing::error!(reason = %err, "failed to open SQLite database; falling back to in-memory storage");
                startup_warnings.push(match err {
                    StorageError::SessionOwned => {
                        "Another Wallora window owns local account storage. Close it and restart this window to sign in."
                    }
                    _ => {
                        "Could not open local SQLite storage. Sign-in is unavailable in this window."
                    }
                });
                Arc::new(
                    SqliteStore::open_in_memory()
                        .expect("in-memory SQLite fallback must open cleanly"),
                )
            }
        };

        let credentials: Arc<dyn CredentialStore> = Arc::new(WindowsCredentialStore::new());

        // Open the cache with the persisted cap before restoring the session so the restore can
        // notify it. The cache starts at generation 0 because a restored session is generation 1
        // and the cache actor ignores scope transitions that do not advance the generation.
        let cache_cap = storage
            .load_local_preferences()
            .map(|prefs| prefs.cache_cap_bytes)
            .unwrap_or_else(|err| {
                tracing::warn!(reason = %err, "could not read the cache cap preference; using the default");
                DEFAULT_CACHE_CAP_BYTES
            });
        let cache = match cache_host.as_deref() {
            Some(host) => {
                let opened = CacheConfig::new(paths.cache_dir.clone(), SessionScope::guest(0))
                    .with_cap_bytes(cache_cap)
                    .and_then(|config| host.open(config));
                match opened {
                    Ok(store) => Some(store),
                    Err(err) => {
                        tracing::warn!(reason = %err, "image cache unavailable; continuing without it");
                        startup_warnings.push(cache_open_warning(&err));
                        None
                    }
                }
            }
            None => {
                startup_warnings.push(
                    "The image cache could not be started, so images will not be cached in this window.",
                );
                None
            }
        };
        let cache_sink: Arc<dyn SessionCacheSink> = match &cache {
            Some(store) => Arc::new(store.clone()),
            None => Arc::new(NoopSessionCacheSink),
        };
        let mut session =
            SessionManager::restore_with_cache(storage, Arc::clone(&credentials), cache_sink);
        if session.notice().is_none() && !startup_warnings.is_empty() {
            session.set_notice(Some(SessionNotice::warning(startup_warnings.join(" "))));
        }

        let initial_proxy = session.local_preferences().proxy.clone();
        let config = WallhavenClientConfig::production().with_proxy(initial_proxy);
        let client = match WallhavenClient::with_config(Arc::clone(&credentials), config) {
            Ok(client) => Arc::new(client),
            Err(_) => {
                tracing::warn!("saved proxy failed transport build; falling back to system proxy");
                Arc::new(
                    WallhavenClient::new(credentials)
                        .expect("production Wallhaven client must build"),
                )
            }
        };

        Self::from_runtime(paths, session, client, cache)
    }

    /// Constructs the app with injected session/client/cache components (used by boot and unit
    /// tests). The `session` must already be wired to `cache` through `restore_with_cache`.
    pub fn from_runtime(
        paths: AppPaths,
        session: SessionManager,
        client: Arc<WallhavenClient>,
        cache: Option<CacheStore>,
    ) -> (Self, Task<Message>) {
        let (proxy_mode, proxy_url_input) = match &session.local_preferences().proxy {
            ProxyConfig::System => (ProxyModeChoice::System, String::new()),
            ProxyConfig::Direct => (ProxyModeChoice::Direct, String::new()),
            ProxyConfig::Manual(url) => (ProxyModeChoice::Manual, url.clone()),
        };

        let cache_cap_input = format_cap_gb(session.local_preferences().cache_cap_bytes);
        let defaults = session.browse_defaults();
        let scope = session.scope();
        let image_guard = ImageGuard::new();
        let thumbnail_loader =
            ThumbnailLoader::from_runtime(Arc::clone(&client), cache.clone(), image_guard.clone());
        let home = GalleryState::new(
            GalleryKind::Home,
            DiscoveryController::with_view(
                scope.clone(),
                DiscoveryView::Latest,
                DiscoveryFilters::from_defaults(&defaults),
            ),
        );
        let search = GalleryState::new(
            GalleryKind::Search,
            DiscoveryController::with_view(
                scope,
                DiscoveryView::Search,
                DiscoveryFilters::from_defaults(&defaults),
            ),
        );
        let collections = CollectionsState::new(CollectionsController::from_session(&session));
        let tag = TagState::new(TagPageController::from_session(&session));
        let uploader = UploaderState::new(UploaderController::from_session(&session));
        let search_resolutions_input = format_resolutions(&defaults.resolutions);
        let search_ratios_input = format_ratios(&defaults.aspect_ratios);
        let ui_prefs = session.local_preferences().ui.sanitized();
        let system_reduced_motion = wallora_windows::system_prefers_reduced_motion();
        let system_transparency = wallora_windows::system_transparency_enabled();
        let system_high_contrast = wallora_windows::system_high_contrast();
        let now = Instant::now();
        let hover_anim = Animation::new(false)
            .duration(Duration::from_millis(190))
            .easing(apple_spring_easing());

        let mut app = Self {
            route: Route::Home,
            nav_stack: Vec::new(),
            route_epoch: 0,
            route_dir: 1.0,
            paths,
            client,
            session,
            connectivity: CacheConnectivity::Online,
            layout: LayoutMetrics::default(),
            active_overlay: None,
            overlay_trigger_focus_id: None,
            header_ids: HeaderFocusIds::new(),
            username_input: String::new(),
            api_key_input: SecretString::new(""),
            sign_in_error: None,
            next_op_id: 1,
            sign_in_in_flight: None,
            refresh_in_flight: None,
            proxy_mode,
            proxy_url_input,
            proxy_feedback: None,
            cache,
            image_guard,
            thumbnail_loader,
            file_publisher: Arc::new(WindowsFilePublisher),
            cache_cap_input,
            cache_cap_feedback: None,
            cache_cap_in_flight: None,
            cache_stats: None,
            launch_browser: wallora_windows::open_wallhaven_in_browser,
            home,
            home_toplist_range: defaults.toplist_range,
            home_site_gaps_expanded: false,
            compact_options_for: None,
            search,
            search_query_input: String::new(),
            search_atleast_input: String::new(),
            search_resolutions_input,
            search_ratios_input,
            search_colors_input: String::new(),
            search_filter_error: None,
            search_filters_draft: None,
            search_filters_expanded: false,
            search_filters_button_id: Id::unique(),
            search_button_id: Id::unique(),
            search_clear_button_id: Id::unique(),
            search_filters_apply_focus_id: Id::unique(),
            search_filters_clear_focus_id: Id::unique(),
            search_filters_cancel_focus_id: Id::unique(),
            search_filters_close_focus_id: Id::unique(),
            search_clear_filters_focus_id: Id::unique(),
            search_input_ids: SearchInputIds::new(),
            similarity_context: None,
            collections,
            collections_username_input: String::new(),
            collections_username_input_id: Id::unique(),
            collections_username_error: None,
            tag,
            uploader,
            detail: None,
            detail_back_focus_id: Id::unique(),
            detail_save_focus_id: Id::unique(),
            ui_prefs,
            vibrancy_active: false,
            system_reduced_motion,
            system_transparency,
            system_high_contrast,
            glass_off: glass_shader::glass_disabled_by_env(),
            settings_active_section: "settings-backdrop-acrylic",
            sidebar_collapsed: false,
            sidebar_slide: None,
            window_id: None,
            window_maximized: false,
            traffic_lights_hovered: false,
            snap_layout: wallora_windows::SnapLayout::default(),
            window_active: true,
            window_minimized: false,
            tile_width_persist_gen: 0,
            os_scale_factor: 1.0,
            tile_width_unsaved: false,
            hovered_tile: None,
            hover_anim,
            hover_anim_now: now,
            spotlight_query: String::new(),
            spotlight_input_id: Id::unique(),
            spotlight_close_id: Id::unique(),
            shortcut_help_close_id: Id::unique(),
            wallhaven_hub_close_id: Id::unique(),
            toast: None,
            notice_hud: None,
            next_toast_id: 0,
            toast_now: now,
            detail_actual_pixels: false,
            detail_web_tools_expanded: true,
            inspector_cache: HashMap::new(),
            inspector_in_flight: None,
            inspector_error: None,
            inspector_save_results: Vec::new(),
            background_saves: Vec::new(),
        };

        let default_size = Size::new(app.layout.window_width, app.layout.window_height);
        app.apply_layout_metrics(default_size / app.scale_factor());

        let startup_task = app.spawn_active_account_refresh(true);
        (app, startup_task)
    }

    /// Runtime application entry point: boots the shell and immediately begins loading `Route::Home`.
    pub fn boot_interactive(
        paths: AppPaths,
        cache_host: Option<Arc<CacheHost>>,
    ) -> (Self, Task<Message>) {
        let (mut app, startup_task) = Self::boot(paths, cache_host);
        let home_task = app.ensure_route_loaded(Route::Home);
        (app, Task::batch([startup_task, home_task]))
    }

    /// Runtime application entry point sized from the clamped work-area window dimensions.
    pub fn boot_interactive_with_size(
        paths: AppPaths,
        cache_host: Option<Arc<CacheHost>>,
        size: Size,
    ) -> (Self, Task<Message>) {
        let (mut app, task) = Self::boot_interactive(paths, cache_host);
        app.apply_layout_metrics(size);
        (app, task)
    }

    pub fn title(&self) -> String {
        format!(
            "Wallora — {} (Unofficial Wallhaven Client)",
            self.route.label()
        )
    }

    pub fn theme(&self) -> Theme {
        if self.system_high_contrast {
            wallora_high_contrast_theme()
        } else {
            wallora_theme()
        }
    }

    pub fn style(&self, theme: &Theme) -> iced::theme::Style {
        if crate::theme::is_high_contrast(theme) {
            return iced::theme::Style {
                background_color: crate::theme::hc::FACE,
                text_color: crate::theme::hc::TEXT,
            };
        }
        iced::theme::Style {
            background_color: self.glass_appearance().app_background_color(),
            text_color: palette::TEXT_PRIMARY,
        }
    }

    pub fn scale_factor(&self) -> f32 {
        self.ui_prefs.ui_scale()
    }

    fn effective_reduce_motion(&self) -> bool {
        self.system_high_contrast
            || self
                .ui_prefs
                .reduce_motion
                .unwrap_or(self.system_reduced_motion)
    }

    /// Resolves how every surface renders from preferences, OS accessibility switches and
    /// whether the window surface is truly translucent.
    fn glass_appearance(&self) -> GlassAppearance {
        self.glass_appearance_for_surface(glass_shader::surface_alpha_opaque())
    }

    fn glass_appearance_for_surface(&self, surface_opaque: bool) -> GlassAppearance {
        GlassAppearance::resolve(GlassInputs {
            backdrop_mode: self.ui_prefs.backdrop_mode,
            vibrancy_applied: self.vibrancy_active,
            surface_opaque,
            system_transparency: self.system_transparency,
            system_high_contrast: self.system_high_contrast,
            reduce_motion: self.effective_reduce_motion(),
            force_frosted: self.glass_off,
        })
    }

    fn glass_ctx(&self) -> GlassCtx {
        GlassCtx::new(self.glass_appearance())
            .with_backdrop_blur(crate::widgets::backdrop_blur::available())
    }

    /// Backdrop mode DWM should apply: a system with transparency effects off gets none.
    fn dwm_backdrop_mode(&self) -> BackdropMode {
        if self.system_transparency && !self.system_high_contrast {
            self.ui_prefs.backdrop_mode
        } else {
            BackdropMode::Solid
        }
    }

    /// Re-reads the OS switches that change how glass renders (transparency effects, high
    /// contrast, animation effects). Returns whether the DWM backdrop that should be applied
    /// changed, so the caller can re-apply it.
    fn refresh_system_appearance(&mut self) -> bool {
        let before = self.dwm_backdrop_mode();
        self.system_transparency = wallora_windows::system_transparency_enabled();
        self.system_high_contrast = wallora_windows::system_high_contrast();
        self.system_reduced_motion = wallora_windows::system_prefers_reduced_motion();
        if self.effective_reduce_motion() {
            self.sidebar_slide = None;
        }
        self.dwm_backdrop_mode() != before
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let opened = iced::window::open_events().map(Message::WindowOpened);
        let resize = iced::window::resize_events().map(|(_id, size)| Message::WindowResized(size));
        let events = iced::event::listen_with(app_keyboard_event);
        // Native closes (X, Alt+F4, taskbar) bypass `WindowCloseRequested`; flush state here too.
        let closed = iced::window::close_events().map(|_id| Message::WindowClosed);
        let mut subs = vec![opened, resize, events, closed];
        if self.subscription_wants_frames() {
            subs.push(iced::window::frames().map(Message::AnimationTick));
        }
        Subscription::batch(subs)
    }

    /// Frame ticks run only while something is animating, so an idle window stays idle.
    fn subscription_wants_frames(&self) -> bool {
        let hover_animating = self.hovered_tile.is_some()
            && self.window_active
            && !self.window_minimized
            && !self.effective_reduce_motion()
            && self.hover_anim.is_animating(self.hover_anim_now);
        let now = self.toast_now;
        let hud_animating = self.window_active
            && self.hud_mounted()
            && (self
                .toast
                .as_ref()
                .is_some_and(|t| t.life.wants_frames(now))
                || self
                    .notice_hud
                    .as_ref()
                    .is_some_and(|n| n.life.wants_frames(now)));
        let sidebar_animating = !self.effective_reduce_motion()
            && self
                .sidebar_slide
                .is_some_and(|slide| slide.is_active(self.hover_anim_now));
        hover_animating || hud_animating || sidebar_animating
    }

    fn sidebar_progress(&self) -> f32 {
        let settled = if self.layout.sidebar_visible {
            1.0
        } else {
            0.0
        };
        if self.effective_reduce_motion() {
            settled
        } else {
            self.sidebar_slide
                .map_or(settled, |slide| slide.value(self.hover_anim_now))
        }
    }

    /// Shows a transient HUD toast and schedules its expiry. Each toast gets a unique id and
    /// every timer carries an epoch, so a stale timer never touches a newer toast.
    fn show_toast(&mut self, level: HudLevel, message: impl Into<String>) -> Task<Message> {
        let now = Instant::now();
        self.toast_now = now;
        let life = self.new_hud_life(hud_visible_for(level), now);
        let ticket = life.ticket(HudSource::Toast, HudPhase::Expire);
        let delay = life.initial_delay();
        self.toast = Some(Toast {
            life,
            level,
            message: message.into(),
        });
        schedule_hud(ticket, delay)
    }

    fn new_hud_life(&mut self, visible_for: Duration, now: Instant) -> HudLife {
        self.next_toast_id = self.next_toast_id.wrapping_add(1);
        HudLife::new(
            self.next_toast_id,
            visible_for,
            now,
            self.effective_reduce_motion(),
        )
    }

    /// Gives the session's current notice the same lifetime as a toast. The notice text is
    /// cleared from the session when it expires so it cannot reappear on the next redraw.
    fn sync_notice_hud(&mut self) -> Task<Message> {
        let Some(notice) = self.session.notice() else {
            self.notice_hud = None;
            return Task::none();
        };
        let revision = self.session.notice_revision();
        if self
            .notice_hud
            .as_ref()
            .is_some_and(|hud| hud.revision == revision)
        {
            return Task::none();
        }
        let now = Instant::now();
        self.toast_now = now;
        let life = self.new_hud_life(hud_visible_for(hud_level_for(notice.level)), now);
        let ticket = life.ticket(HudSource::Notice, HudPhase::Expire);
        let delay = life.initial_delay();
        self.notice_hud = Some(NoticeHud { revision, life });
        schedule_hud(ticket, delay)
    }

    fn hud_life_mut(&mut self, source: HudSource) -> Option<&mut HudLife> {
        match source {
            HudSource::Toast => self.toast.as_mut().map(|t| &mut t.life),
            HudSource::Notice => self.notice_hud.as_mut().map(|n| &mut n.life),
        }
    }

    fn remove_hud(&mut self, source: HudSource) {
        match source {
            HudSource::Toast => self.toast = None,
            HudSource::Notice => {
                self.notice_hud = None;
                self.session.set_notice(None);
            }
        }
    }

    fn handle_hud_timer(&mut self, ticket: HudTicket) -> Task<Message> {
        if ticket.source == HudSource::Notice
            && self
                .notice_hud
                .as_ref()
                .is_none_or(|hud| hud.revision != self.session.notice_revision())
        {
            return Task::none();
        }
        let now = Instant::now();
        self.toast_now = now;
        let Some(life) = self.hud_life_mut(ticket.source) else {
            return Task::none();
        };
        if life.id != ticket.id {
            return Task::none();
        }
        match ticket.phase {
            HudPhase::Expire => match life.expire(ticket.epoch, now) {
                Expiry::Ignore => Task::none(),
                Expiry::Remove => {
                    self.remove_hud(ticket.source);
                    Task::none()
                }
                Expiry::Fade(delay) => {
                    let next = life.ticket(ticket.source, HudPhase::Remove);
                    schedule_hud(next, delay)
                }
            },
            HudPhase::Remove => {
                if life.should_remove(ticket.epoch) {
                    self.remove_hud(ticket.source);
                }
                Task::none()
            }
        }
    }

    /// Applies a pointer or keyboard hold change and re-arms the expiry timer on release.
    fn hud_hold_changed(
        &mut self,
        source: HudSource,
        id: u64,
        change: impl FnOnce(&mut HudLife, Instant) -> Option<Duration>,
    ) -> Task<Message> {
        let now = Instant::now();
        self.toast_now = now;
        let Some(life) = self.hud_life_mut(source).filter(|life| life.id == id) else {
            return Task::none();
        };
        match change(life, now) {
            Some(delay) => {
                let ticket = life.ticket(source, HudPhase::Expire);
                schedule_hud(ticket, delay)
            }
            None => Task::none(),
        }
    }

    /// Asks the widget tree which HUD dismiss control (if any) holds keyboard focus.
    fn hud_focus_probe(&self) -> Task<Message> {
        if !self.hud_mounted() {
            return Task::none();
        }
        let mut probes = Vec::new();
        if let Some(notice) = &self.notice_hud {
            let id = notice.life.id;
            probes.push(
                operation::is_focused(self.header_ids.hud_dismiss.clone())
                    .map(move |focused| Message::HudFocus(HudSource::Notice, id, focused)),
            );
        }
        if let Some(toast) = &self.toast {
            let id = toast.life.id;
            probes.push(
                operation::is_focused(self.header_ids.toast_dismiss.clone())
                    .map(move |focused| Message::HudFocus(HudSource::Toast, id, focused)),
            );
        }
        Task::batch(probes)
    }

    fn hud_holds_focus(&self) -> bool {
        // Cheap guard so pointer presses only probe while a HUD could have focus.
        self.toast.is_some() || self.notice_hud.is_some()
    }

    fn hud_mounted(&self) -> bool {
        self.active_overlay.is_none() && !self.window_minimized
    }

    fn gallery(&self, kind: GalleryKind) -> &GalleryState {
        match kind {
            GalleryKind::Home => &self.home,
            GalleryKind::Search => &self.search,
            GalleryKind::Collections | GalleryKind::Tag | GalleryKind::Uploader => {
                unreachable!("non-discovery gallery uses its own state")
            }
        }
    }

    fn gallery_mut(&mut self, kind: GalleryKind) -> &mut GalleryState {
        match kind {
            GalleryKind::Home => &mut self.home,
            GalleryKind::Search => &mut self.search,
            GalleryKind::Collections | GalleryKind::Tag | GalleryKind::Uploader => {
                unreachable!("non-discovery gallery uses its own state")
            }
        }
    }

    fn active_gallery_kind(&self) -> Option<GalleryKind> {
        match self.route {
            Route::Home => Some(GalleryKind::Home),
            Route::Search => Some(GalleryKind::Search),
            Route::Collections => Some(GalleryKind::Collections),
            Route::Tag(_) => Some(GalleryKind::Tag),
            Route::Uploader(_) => Some(GalleryKind::Uploader),
            Route::Detail(_) | Route::Account | Route::Settings => None,
        }
    }

    fn gallery_items(&self, kind: GalleryKind) -> &[Wallpaper] {
        match kind {
            GalleryKind::Home => self.home.controller.items(),
            GalleryKind::Search => self.search.controller.items(),
            GalleryKind::Collections => self.collections.controller.items(),
            GalleryKind::Tag => self.tag.controller.items(),
            GalleryKind::Uploader => self.uploader.controller.items(),
        }
    }

    fn gallery_selected(&self, kind: GalleryKind) -> Option<usize> {
        match kind {
            GalleryKind::Home => self.home.selected,
            GalleryKind::Search => self.search.selected,
            GalleryKind::Collections => self.collections.selected,
            GalleryKind::Tag => self.tag.selected,
            GalleryKind::Uploader => self.uploader.selected,
        }
    }

    fn set_gallery_selected(&mut self, kind: GalleryKind, selected: Option<usize>) {
        let selected_id =
            selected.and_then(|idx| self.gallery_items(kind).get(idx).map(|w| w.id.clone()));
        match kind {
            GalleryKind::Home => {
                self.home.selected = selected;
                self.home.selected_id = selected_id;
            }
            GalleryKind::Search => {
                self.search.selected = selected;
                self.search.selected_id = selected_id;
            }
            GalleryKind::Collections => {
                self.collections.selected = selected;
                self.collections.selected_id = selected_id;
            }
            GalleryKind::Tag => {
                self.tag.selected = selected;
                self.tag.selected_id = selected_id;
            }
            GalleryKind::Uploader => {
                self.uploader.selected = selected;
                self.uploader.selected_id = selected_id;
            }
        }
    }

    fn gallery_focus_id(&self, kind: GalleryKind) -> &Id {
        match kind {
            GalleryKind::Home => &self.home.focus_id,
            GalleryKind::Search => &self.search.focus_id,
            GalleryKind::Collections => &self.collections.focus_id,
            GalleryKind::Tag => &self.tag.focus_id,
            GalleryKind::Uploader => &self.uploader.focus_id,
        }
    }

    fn gallery_retry_focus_id(&self, kind: GalleryKind) -> &Id {
        match kind {
            GalleryKind::Home => &self.home.retry_focus_id,
            GalleryKind::Search => &self.search.retry_focus_id,
            GalleryKind::Collections => &self.collections.retry_focus_id,
            GalleryKind::Tag => &self.tag.retry_focus_id,
            GalleryKind::Uploader => &self.uploader.retry_focus_id,
        }
    }

    fn gallery_is_failed(&self, kind: GalleryKind) -> bool {
        let status = match kind {
            GalleryKind::Home => self.home.controller.status(),
            GalleryKind::Search => self.search.controller.status(),
            GalleryKind::Collections => self.collections.controller.items_status(),
            GalleryKind::Tag => self.tag.controller.items_status(),
            GalleryKind::Uploader => self.uploader.controller.status(),
        };
        matches!(status, DiscoveryStatus::Failed { .. })
    }

    fn sync_selection_by_id(&mut self, kind: GalleryKind) {
        let items = self.gallery_items(kind);
        let metrics = self.gallery_metrics(kind);
        let prev_id = match kind {
            GalleryKind::Home => self.home.selected_id.clone(),
            GalleryKind::Search => self.search.selected_id.clone(),
            GalleryKind::Collections => self.collections.selected_id.clone(),
            GalleryKind::Tag => self.tag.selected_id.clone(),
            GalleryKind::Uploader => self.uploader.selected_id.clone(),
        };
        let (next_idx, next_id) = if items.is_empty() {
            (None, None)
        } else if let Some(id) = prev_id {
            if let Some(pos) = items.iter().position(|w| w.id == id) {
                (Some(pos), Some(id))
            } else {
                let first_vis = metrics
                    .visible_item_range(items.len())
                    .start
                    .min(items.len() - 1);
                (Some(first_vis), Some(items[first_vis].id.clone()))
            }
        } else {
            (None, None)
        };
        match kind {
            GalleryKind::Home => {
                self.home.selected = next_idx;
                self.home.selected_id = next_id;
            }
            GalleryKind::Search => {
                self.search.selected = next_idx;
                self.search.selected_id = next_id;
            }
            GalleryKind::Collections => {
                self.collections.selected = next_idx;
                self.collections.selected_id = next_id;
            }
            GalleryKind::Tag => {
                self.tag.selected = next_idx;
                self.tag.selected_id = next_id;
            }
            GalleryKind::Uploader => {
                self.uploader.selected = next_idx;
                self.uploader.selected_id = next_id;
            }
        }
    }

    fn gallery_metrics(&self, kind: GalleryKind) -> &GridMetrics {
        match kind {
            GalleryKind::Home => &self.home.metrics,
            GalleryKind::Search => &self.search.metrics,
            GalleryKind::Collections => &self.collections.metrics,
            GalleryKind::Tag => &self.tag.metrics,
            GalleryKind::Uploader => &self.uploader.metrics,
        }
    }

    fn gallery_metrics_mut(&mut self, kind: GalleryKind) -> &mut GridMetrics {
        match kind {
            GalleryKind::Home => &mut self.home.metrics,
            GalleryKind::Search => &mut self.search.metrics,
            GalleryKind::Collections => &mut self.collections.metrics,
            GalleryKind::Tag => &mut self.tag.metrics,
            GalleryKind::Uploader => &mut self.uploader.metrics,
        }
    }

    fn gallery_scrollable_id(&self, kind: GalleryKind) -> &Id {
        match kind {
            GalleryKind::Home => &self.home.scrollable_id,
            GalleryKind::Search => &self.search.scrollable_id,
            GalleryKind::Collections => &self.collections.scrollable_id,
            GalleryKind::Tag => &self.tag.scrollable_id,
            GalleryKind::Uploader => &self.uploader.scrollable_id,
        }
    }

    fn gallery_generation_and_thumbnails_mut(
        &mut self,
        kind: GalleryKind,
    ) -> (u64, &mut HashMap<WallpaperId, ThumbnailEntry>) {
        match kind {
            GalleryKind::Home => (self.home.controller.generation(), &mut self.home.thumbnails),
            GalleryKind::Search => (
                self.search.controller.generation(),
                &mut self.search.thumbnails,
            ),
            GalleryKind::Collections => (
                self.collections.controller.items_generation(),
                &mut self.collections.thumbnails,
            ),
            GalleryKind::Tag => (
                self.tag.controller.items_generation(),
                &mut self.tag.thumbnails,
            ),
            GalleryKind::Uploader => (
                self.uploader.controller.generation(),
                &mut self.uploader.thumbnails,
            ),
        }
    }

    fn spawn_next_gallery_page(&mut self, kind: GalleryKind) -> Option<Task<Message>> {
        match kind {
            GalleryKind::Home | GalleryKind::Search => {
                let req = self.gallery_mut(kind).controller.request_next_page()?;
                Some(self.spawn_page_request(kind, req))
            }
            GalleryKind::Collections => {
                let req = self.collections.controller.request_next_page()?;
                Some(self.spawn_collection_items_request(req))
            }
            GalleryKind::Tag => {
                let req = self.tag.controller.request_next_page()?;
                Some(self.spawn_tag_page_request(req))
            }
            GalleryKind::Uploader => {
                let req = self.uploader.controller.request_next_page()?;
                Some(self.spawn_uploader_page_request(req))
            }
        }
    }

    fn sync_search_inputs_to_defaults(&mut self, defaults: &BrowseDefaults) {
        self.search_query_input.clear();
        self.search_atleast_input.clear();
        self.search_resolutions_input = format_resolutions(&defaults.resolutions);
        self.search_ratios_input = format_ratios(&defaults.aspect_ratios);
        self.search_colors_input.clear();
        self.search_filter_error = None;
    }

    fn spawn_page_request(&mut self, kind: GalleryKind, request: PageRequest) -> Task<Message> {
        let client = Arc::clone(&self.client);
        let generation = request.generation;
        let scope = request.scope.clone();
        let page = request.page;

        let gallery = self.gallery_mut(kind);
        if let Some(prev) = gallery.page_in_flight.take() {
            prev.handle.abort();
        }

        let (task, handle) = Task::perform(
            async move { fetch_page(client.as_ref(), request).await },
            move |response| Message::DiscoveryPageLoaded {
                kind,
                response: Box::new(response),
            },
        )
        .abortable();

        gallery.page_in_flight = Some(InFlightPage {
            generation,
            scope,
            page,
            handle: handle.abort_on_drop(),
        });
        task
    }

    fn reload_gallery(&mut self, kind: GalleryKind, request: PageRequest) -> Task<Message> {
        let scroll_task = self.gallery_mut(kind).clear_for_reload();
        let fetch_task = self.spawn_page_request(kind, request);
        if scroll_task.units() == 0 {
            fetch_task
        } else {
            Task::batch([scroll_task, fetch_task])
        }
    }

    fn sync_gallery_thumbnails(&mut self, kind: GalleryKind) -> Task<Message> {
        let thumb_size = self.session.browse_defaults().thumb_size;
        let loader = self.thumbnail_loader.clone();
        match kind {
            GalleryKind::Home => self.home.sync_visible_thumbnails(&loader, &thumb_size),
            GalleryKind::Search => self.search.sync_visible_thumbnails(&loader, &thumb_size),
            GalleryKind::Collections => self
                .collections
                .sync_visible_thumbnails(&loader, &thumb_size),
            GalleryKind::Tag => self.tag.sync_visible_thumbnails(&loader, &thumb_size),
            GalleryKind::Uploader => self.uploader.sync_visible_thumbnails(&loader, &thumb_size),
        }
    }

    fn spawn_tag_metadata_request(&mut self, request: TagMetadataRequest) -> Task<Message> {
        let client = Arc::clone(&self.client);
        let generation = request.generation;
        let scope = request.scope.clone();
        let tag_id = request.tag_id;

        if let Some(prev) = self.tag.metadata_in_flight.take() {
            prev.handle.abort();
        }

        let (task, handle) = Task::perform(
            async move { fetch_tag_metadata(client.as_ref(), request).await },
            |response| Message::TagMetadataLoaded(Box::new(response)),
        )
        .abortable();

        self.tag.metadata_in_flight = Some(InFlightTagMetadata {
            generation,
            scope,
            tag_id,
            handle: handle.abort_on_drop(),
        });
        task
    }

    fn spawn_tag_page_request(&mut self, request: PageRequest) -> Task<Message> {
        let client = Arc::clone(&self.client);
        let generation = request.generation;
        let scope = request.scope.clone();
        let page = request.page;

        if let Some(prev) = self.tag.page_in_flight.take() {
            prev.handle.abort();
        }

        let (task, handle) = Task::perform(
            async move { fetch_page(client.as_ref(), request).await },
            |response| Message::TagPageLoaded(Box::new(response)),
        )
        .abortable();

        self.tag.page_in_flight = Some(InFlightPage {
            generation,
            scope,
            page,
            handle: handle.abort_on_drop(),
        });
        task
    }

    fn reload_tag_items(&mut self, request: PageRequest) -> Task<Message> {
        let scroll_task = self.tag.clear_items_for_reload();
        let fetch_task = self.spawn_tag_page_request(request);
        if scroll_task.units() == 0 {
            fetch_task
        } else {
            Task::batch([scroll_task, fetch_task])
        }
    }

    fn reload_tag_all(&mut self, reqs: TagLoadRequests) -> Task<Message> {
        let scroll_task = self.tag.clear_items_for_reload();
        let meta_task = self.spawn_tag_metadata_request(reqs.metadata);
        let page_task = self.spawn_tag_page_request(reqs.page);
        if scroll_task.units() == 0 {
            Task::batch([meta_task, page_task])
        } else {
            Task::batch([scroll_task, meta_task, page_task])
        }
    }

    fn spawn_uploader_page_request(&mut self, request: PageRequest) -> Task<Message> {
        let client = Arc::clone(&self.client);
        let generation = request.generation;
        let scope = request.scope.clone();
        let page = request.page;

        if let Some(prev) = self.uploader.page_in_flight.take() {
            prev.handle.abort();
        }

        let (task, handle) = Task::perform(
            async move { fetch_page(client.as_ref(), request).await },
            |response| Message::UploaderPageLoaded(Box::new(response)),
        )
        .abortable();

        self.uploader.page_in_flight = Some(InFlightPage {
            generation,
            scope,
            page,
            handle: handle.abort_on_drop(),
        });
        task
    }

    fn reload_uploader_items(&mut self, request: PageRequest) -> Task<Message> {
        let scroll_task = self.uploader.clear_for_reload();
        let fetch_task = self.spawn_uploader_page_request(request);
        if scroll_task.units() == 0 {
            fetch_task
        } else {
            Task::batch([scroll_task, fetch_task])
        }
    }

    fn push_nav_stack(&mut self, route: Route) {
        if self.nav_stack.last() == Some(&route) {
            return;
        }
        if self.nav_stack.len() >= MAX_NAV_STACK {
            self.nav_stack.remove(0);
        }
        self.nav_stack.push(route);
    }

    fn back_label_for_stack(&self) -> &'static str {
        match self.nav_stack.last() {
            Some(Route::Home) => "Back to Browse",
            Some(Route::Search) => "Back to Search",
            Some(Route::Collections) => "Back to Collections",
            Some(Route::Tag(_)) => "Back to Tag",
            Some(Route::Uploader(_)) => "Back to Uploader",
            Some(Route::Detail(_)) => "Back to Wallpaper",
            Some(Route::Account) => "Back to Account",
            Some(Route::Settings) => "Back to Settings",
            None => "Back to Browse",
        }
    }

    fn cancel_active_route_view_work(&mut self, route: &Route) {
        match route {
            Route::Home => self.home.cancel_in_flight_thumbnails(),
            Route::Search => self.search.cancel_in_flight_thumbnails(),
            Route::Collections => self.collections.cancel_in_flight_thumbnails(),
            Route::Tag(_) => self.tag.cancel_in_flight_thumbnails(),
            Route::Uploader(_) => self.uploader.cancel_in_flight_thumbnails(),
            Route::Detail(_) => self.clear_detail(),
            Route::Account | Route::Settings => {}
        }
    }

    fn spawn_collection_list_request(&mut self, request: CollectionListRequest) -> Task<Message> {
        let client = Arc::clone(&self.client);
        let generation = request.generation;
        let scope = request.scope.clone();

        if let Some(prev) = self.collections.list_in_flight.take() {
            prev.handle.abort();
        }

        let (task, handle) = Task::perform(
            async move { fetch_user_collections(client.as_ref(), request).await },
            |response| Message::CollectionsUserListLoaded(Box::new(response)),
        )
        .abortable();

        self.collections.list_in_flight = Some(InFlightCollectionList {
            generation,
            scope,
            handle: handle.abort_on_drop(),
        });
        task
    }

    fn spawn_collection_items_request(&mut self, request: CollectionItemsRequest) -> Task<Message> {
        let client = Arc::clone(&self.client);
        let generation = request.generation;
        let scope = request.scope.clone();
        let page = request.page;

        if let Some(prev) = self.collections.page_in_flight.take() {
            prev.handle.abort();
        }

        let (task, handle) = Task::perform(
            async move { fetch_collection_items(client.as_ref(), request).await },
            |response| Message::CollectionsItemsPageLoaded(Box::new(response)),
        )
        .abortable();

        self.collections.page_in_flight = Some(InFlightPage {
            generation,
            scope,
            page,
            handle: handle.abort_on_drop(),
        });
        task
    }

    fn reload_collections_items(&mut self, request: CollectionItemsRequest) -> Task<Message> {
        let scroll_task = self.collections.clear_items_for_reload();
        let fetch_task = self.spawn_collection_items_request(request);
        if scroll_task.units() == 0 {
            fetch_task
        } else {
            Task::batch([scroll_task, fetch_task])
        }
    }

    fn ensure_route_loaded(&mut self, route: Route) -> Task<Message> {
        let kind = match route {
            Route::Home => GalleryKind::Home,
            Route::Search => GalleryKind::Search,
            Route::Collections => {
                return self.sync_gallery_thumbnails(GalleryKind::Collections);
            }
            Route::Tag(id) => {
                let needs_load = self.tag.controller.tag_id() != Some(id)
                    || (*self.tag.controller.items_status() == DiscoveryStatus::Idle
                        && !self.tag.controller.is_loading_items()
                        && *self.tag.controller.metadata_status() == TagMetadataStatus::Idle
                        && !self.tag.controller.is_loading_metadata());
                if needs_load {
                    return match self.tag.controller.open_tag(id, None) {
                        Ok(reqs) => self.reload_tag_all(reqs),
                        Err(_) => Task::none(),
                    };
                }
                return self.sync_gallery_thumbnails(GalleryKind::Tag);
            }
            Route::Uploader(username) => {
                let needs_load = self.uploader.controller.username() != Some(username.as_str())
                    || (*self.uploader.controller.status() == DiscoveryStatus::Idle
                        && !self.uploader.controller.is_loading());
                if needs_load {
                    return match self.uploader.controller.open_uploader(&username) {
                        Ok(req) => self.reload_uploader_items(req),
                        Err(_) => Task::none(),
                    };
                }
                return self.sync_gallery_thumbnails(GalleryKind::Uploader);
            }
            Route::Detail(_) | Route::Account | Route::Settings => return Task::none(),
        };
        let gallery = self.gallery_mut(kind);
        if *gallery.controller.status() == DiscoveryStatus::Idle && !gallery.controller.is_loading()
        {
            let req = gallery.controller.refresh();
            self.spawn_page_request(kind, req)
        } else {
            self.sync_gallery_thumbnails(kind)
        }
    }

    fn clear_detail(&mut self) {
        if let Some(mut detail) = self.detail.take() {
            // An in-progress save outlives the Detail route: leaving Detail (or opening another
            // wallpaper) must not silently cancel it and strand a `.part` file.
            if let DetailDownloadState::Downloading {
                op_id,
                scope,
                target,
                bytes_written,
                total_bytes,
                cancel,
                handle,
            } = std::mem::replace(&mut detail.download, DetailDownloadState::Idle)
            {
                self.background_saves.push(BackgroundSave {
                    op_id,
                    scope,
                    id: detail.wallpaper_id.clone(),
                    target,
                    bytes_written,
                    total_bytes,
                    cancel,
                    _handle: handle,
                });
            }
            detail.cancel_all();
        }
    }

    /// Evicts far-away loaded thumbnails of `kind` once its resident count or bytes exceed the
    /// budget. Visible tiles are always kept.
    fn enforce_thumbnail_budget(&mut self, kind: GalleryKind) {
        let over = {
            let (_, thumbnails) = self.gallery_generation_and_thumbnails_mut(kind);
            let (count, bytes) = loaded_thumbnail_totals(thumbnails);
            count > MAX_RESIDENT_THUMBNAILS || bytes > MAX_RESIDENT_THUMBNAIL_BYTES
        };
        if !over {
            return;
        }
        // Rare path: snapshot the item order so the map can be borrowed mutably.
        let items = self.gallery_items(kind).to_vec();
        let visible = self.gallery_metrics(kind).visible_item_range(items.len());
        let (_, thumbnails) = self.gallery_generation_and_thumbnails_mut(kind);
        evict_excess_loaded_thumbnails(thumbnails, &items, &visible);
    }

    /// Whether `id` is already being saved by a background (detached) download.
    fn is_saving_in_background(&self, id: &WallpaperId) -> bool {
        self.background_saves.iter().any(|s| &s.id == id)
    }

    /// Cancels saves that continued in the background (session scope changes only).
    fn cancel_background_saves(&mut self) {
        for save in self.background_saves.drain(..) {
            save.cancel.cancel();
        }
    }

    fn clear_detail_and_return_to_gallery(&mut self) {
        let return_to = self.detail.as_ref().map(|d| d.return_to);
        self.clear_detail();
        if matches!(self.route, Route::Detail(_)) {
            self.route = match return_to.unwrap_or(GalleryKind::Home) {
                GalleryKind::Home => Route::Home,
                GalleryKind::Search => Route::Search,
                GalleryKind::Collections => Route::Collections,
                GalleryKind::Tag => self.tag.controller.tag_id().map_or(Route::Home, Route::Tag),
                GalleryKind::Uploader => self
                    .uploader
                    .controller
                    .username()
                    .map_or(Route::Home, |u| Route::Uploader(u.to_string())),
            };
        }
    }

    fn request_cache_stats(&self) -> Task<Message> {
        match &self.cache {
            Some(cache) => {
                let cache = cache.clone();
                Task::perform(
                    async move { cache.stats().await },
                    Message::CacheStatsLoaded,
                )
            }
            None => Task::none(),
        }
    }

    fn is_connectivity_error(error: &ProviderError) -> bool {
        matches!(error, ProviderError::Network | ProviderError::Timeout)
    }

    fn set_connectivity(&mut self, next: CacheConnectivity) {
        if self.connectivity == next {
            return;
        }
        self.connectivity = next;
        let stale = next == CacheConnectivity::Offline;
        if let Some(cache) = &self.cache {
            cache.notify_connectivity(next);
        }
        mark_thumbnails_stale(&mut self.home.thumbnails, stale);
        mark_thumbnails_stale(&mut self.search.thumbnails, stale);
        mark_thumbnails_stale(&mut self.collections.thumbnails, stale);
        mark_thumbnails_stale(&mut self.tag.thumbnails, stale);
        mark_thumbnails_stale(&mut self.uploader.thumbnails, stale);
        if let Some(detail) = &mut self.detail
            && let DetailPreviewState::Loaded {
                stale: preview_stale,
                ..
            } = &mut detail.preview
        {
            *preview_stale = stale;
        }
    }

    fn record_provider_ok(&mut self) {
        self.set_connectivity(CacheConnectivity::Online);
    }

    fn record_provider_error(&mut self, error: &ProviderError) {
        if Self::is_connectivity_error(error) {
            self.set_connectivity(CacheConnectivity::Offline);
        }
    }

    fn gallery_offline_cached_visible(&self, kind: GalleryKind) -> bool {
        self.connectivity == CacheConnectivity::Offline && !self.gallery_items(kind).is_empty()
    }

    fn detail_offline_cached_visible(&self) -> bool {
        self.connectivity == CacheConnectivity::Offline
            && self.detail.as_ref().is_some_and(|detail| {
                detail.wallpaper().is_some()
                    || matches!(detail.preview, DetailPreviewState::Loaded { .. })
            })
    }

    fn prune_gallery_after_page_one(&mut self, kind: GalleryKind) -> Task<Message> {
        match kind {
            GalleryKind::Home => {
                let items = self.home.controller.items().to_vec();
                prune_thumbnails_to_items(&mut self.home.thumbnails, &items);
            }
            GalleryKind::Search => {
                let items = self.search.controller.items().to_vec();
                prune_thumbnails_to_items(&mut self.search.thumbnails, &items);
            }
            GalleryKind::Collections => {
                let items = self.collections.controller.items().to_vec();
                prune_thumbnails_to_items(&mut self.collections.thumbnails, &items);
            }
            GalleryKind::Tag => {
                let items = self.tag.controller.items().to_vec();
                prune_thumbnails_to_items(&mut self.tag.thumbnails, &items);
            }
            GalleryKind::Uploader => {
                let items = self.uploader.controller.items().to_vec();
                prune_thumbnails_to_items(&mut self.uploader.thumbnails, &items);
            }
        }
        self.sync_selection_by_id(kind);
        self.clamp_gallery_scroll(kind)
    }

    fn clamp_gallery_scroll(&mut self, kind: GalleryKind) -> Task<Message> {
        let metrics = self.gallery_metrics(kind);
        let offset = metrics.clamped_scroll_y(self.gallery_items(kind).len());
        if offset == metrics.scroll_y {
            return Task::none();
        }

        self.gallery_metrics_mut(kind).scroll_y = offset;
        if self.active_gallery_kind() == Some(kind) {
            // Keeping a selected tile in view eases instead of jumping.
            glide_page(
                self.gallery_scrollable_id(kind).clone(),
                ScrollRequest::To(offset),
            )
        } else {
            Task::none()
        }
    }

    /// The custom caption gets its own drag row only when the header is narrow and there is
    /// vertical room; short windows keep the caption inline so the gallery keeps its height.
    fn separate_caption_row_for(&self, layout: &LayoutMetrics) -> bool {
        layout.show_settings_in_menu() && !layout.compact_height
    }

    fn compact_options_open(&self) -> bool {
        self.compact_options_for.as_ref() == Some(&self.route)
    }

    /// Height of the page region a folded drawer shares with the gallery. Unlike
    /// `LayoutMetrics::gallery_avail_height`, the shell header counts even when the sidebar is
    /// docked: the measured viewport at 1100x370 is 104 px below the window, not 52.
    fn compact_drawer_region_height(&self) -> f32 {
        (self.layout.window_height
            - self.layout.header_height
            - self.layout.gallery_toolbar_height
            - self.layout.vertical_gutter * 2.0)
            .max(0.0)
    }

    /// Tallest the folded options drawer may grow in the current window; `chrome` is what the
    /// route adds around it (the gap above the grid, plus any extra rows it shows when open).
    fn compact_options_drawer_max(&self, chrome: f32) -> f32 {
        views::compact_drawer_max(
            self.compact_drawer_region_height(),
            views::COMPACT_OPTIONS_DRAWER_MAX,
            chrome,
        )
    }

    fn apply_layout_metrics(&mut self, size: Size) {
        let mut layout = LayoutMetrics::from_window_state(
            size.width,
            size.height,
            self.sidebar_collapsed,
            self.ui_prefs.inspector_open,
        );
        if self.separate_caption_row_for(&layout) {
            layout.header_height += CAPTION_TARGET_SIZE + 12.0;
        }
        if layout.breakpoint != ShellBreakpoint::Expanded {
            self.sidebar_slide = None;
        }
        self.layout = layout;
        let full_w = layout.gallery_avail_width(false, 0.0, true);
        let collections_w = layout.gallery_avail_width(true, COLLECTIONS_SIDEBAR_WIDTH, true);
        let h = layout.gallery_avail_height();
        let tile_px = self.ui_prefs.tile_target_width_px;
        for (metrics, avail_w) in [
            (&mut self.home.metrics, full_w),
            (&mut self.search.metrics, full_w),
            (&mut self.collections.metrics, collections_w),
            (&mut self.tag.metrics, full_w),
            (&mut self.uploader.metrics, full_w),
        ] {
            metrics.set_tile_target_width(tile_px);
            metrics.set_layout_with_compact(size.width, avail_w, h, layout.compact_height);
        }
    }

    fn seed_search_filters_draft(&self) -> SearchFiltersDraft {
        SearchFiltersDraft::from_applied(
            self.search.controller.filters(),
            &self.search_atleast_input,
            &self.search_resolutions_input,
            &self.search_ratios_input,
            &self.search_colors_input,
        )
    }

    fn clear_overlay_and_draft(&mut self) -> Option<Id> {
        let was_open = self.active_overlay.take().is_some()
            || self.search_filters_expanded
            || self.search_filters_draft.is_some();
        self.search_filters_expanded = false;
        self.search_filters_draft = None;
        let trigger = self.overlay_trigger_focus_id.take();
        if was_open { trigger } else { None }
    }

    fn dismiss_active_overlay(&mut self) -> Task<Message> {
        if let Some(id) = self.clear_overlay_and_draft() {
            operation::focus(self.overlay_return_focus(id))
        } else {
            Task::none()
        }
    }

    fn overlay_return_focus(&self, trigger: Id) -> Id {
        if trigger == self.header_ids.shortcut_help_button
            || (!self.layout.sidebar_visible && trigger == self.header_ids.wallhaven_hub_button)
        {
            self.header_ids.compact_menu_button.clone()
        } else {
            trigger
        }
    }

    fn allocate_op_id(&mut self) -> u64 {
        let id = self.next_op_id;
        self.next_op_id += 1;
        id
    }

    fn cancel_sign_in(&mut self) {
        if let Some(op) = self.sign_in_in_flight.take() {
            op.handle.abort();
        }
        self.api_key_input = SecretString::new("");
        self.sign_in_error = None;
    }

    fn report_sign_in_error(&mut self, error: SignInError) {
        if self.route == Route::Account {
            self.sign_in_error = Some(error.to_string());
        } else {
            self.session
                .set_notice(Some(SessionNotice::error(error.to_string())));
        }
    }

    fn retire_changed_scope(&mut self, previous: &SessionScope) -> Option<Task<Message>> {
        if self.session.scope() == *previous {
            return None;
        }
        if let Some(op) = self.refresh_in_flight.take() {
            op.handle.abort();
        }
        self.cancel_sign_in();
        self.clear_overlay_and_draft();
        self.similarity_context = None;
        self.nav_stack.clear();
        self.clear_detail_and_return_to_gallery();

        let scope = self.session.scope();
        let defaults = self.session.browse_defaults();
        self.home_toplist_range = defaults.toplist_range;

        let home_view = match self.home.controller.view() {
            DiscoveryView::Toplist { .. } => DiscoveryView::Toplist {
                range: self.home_toplist_range,
            },
            other => other,
        };
        self.home.reset_for_scope(
            scope.clone(),
            home_view,
            DiscoveryFilters::from_defaults(&defaults),
            false,
        );
        self.search.reset_for_scope(
            scope,
            DiscoveryView::Search,
            DiscoveryFilters::from_defaults(&defaults),
            true,
        );
        self.sync_search_inputs_to_defaults(&defaults);

        self.collections.clear_all_work();
        self.collections.controller.sync_session(&self.session);
        self.collections_username_input.clear();
        self.collections_username_error = None;

        self.tag.clear_all_work();
        self.tag.controller.sync_session(&self.session);

        self.uploader.clear_all_work();
        self.uploader.controller.sync_session(&self.session);

        self.hovered_tile = None;
        self.toast = None;
        self.notice_hud = None;
        self.cancel_background_saves();
        self.inspector_cache.clear();
        self.inspector_error = None;
        self.inspector_save_results.clear();
        if let Some((_, op)) = self.inspector_in_flight.take() {
            op.handle.abort();
        }

        Some(self.ensure_route_loaded(self.route.clone()))
    }

    fn apply_updated_browse_defaults(&mut self, defaults: &BrowseDefaults) -> Task<Message> {
        let scope = self.session.scope();
        self.home_toplist_range = defaults.toplist_range;
        self.tag.controller.sync_session(&self.session);
        self.uploader.controller.sync_session(&self.session);
        let next_filters = DiscoveryFilters::from_defaults(defaults);
        let next_home_view = match self.home.controller.view() {
            DiscoveryView::Toplist { .. } => DiscoveryView::Toplist {
                range: self.home_toplist_range,
            },
            other => other,
        };

        if self.search_filters_draft.is_none()
            && *self.search.controller.status() == DiscoveryStatus::Idle
            && !self.search.controller.is_loading()
            && self.search_query_input.is_empty()
            && self.search_atleast_input.is_empty()
            && self.search_colors_input.is_empty()
        {
            self.similarity_context = None;
            self.search.reset_for_scope(
                scope.clone(),
                DiscoveryView::Search,
                next_filters.clone(),
                false,
            );
            self.sync_search_inputs_to_defaults(defaults);
        }

        let home_changed = self.home.controller.view() != next_home_view
            || self.home.controller.filters() != &next_filters;
        if !home_changed {
            return Task::none();
        }

        let was_idle = *self.home.controller.status() == DiscoveryStatus::Idle
            && !self.home.controller.is_loading();
        let scroll_task = self.home.clear_for_reload();
        self.home
            .controller
            .reset_for_scope(scope, next_home_view, next_filters, false);
        if !was_idle && self.route == Route::Home {
            let req = self.home.controller.refresh();
            let fetch_task = self.spawn_page_request(GalleryKind::Home, req);
            if scroll_task.units() == 0 {
                fetch_task
            } else {
                Task::batch([scroll_task, fetch_task])
            }
        } else {
            scroll_task
        }
    }

    fn spawn_active_account_refresh(&mut self, reverify: bool) -> Task<Message> {
        if self.refresh_in_flight.is_some() {
            return Task::none();
        }
        let Some(account) = self.session.active_account() else {
            return Task::none();
        };
        let username = account.username.clone();
        let scope = self.session.scope();
        let request_scope = scope.clone();
        let client = Arc::clone(&self.client);
        let id = self.allocate_op_id();

        let (task, handle) = Task::perform(
            async move {
                fetch_account_refresh(client.as_ref(), request_scope, username, reverify).await
            },
            move |payload| Message::AccountRefreshFinished { op_id: id, payload },
        )
        .abortable();
        self.refresh_in_flight = Some(InFlight {
            id,
            scope,
            handle: handle.abort_on_drop(),
        });
        task
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let route_before = self.route.clone();
        let back_target = self.nav_stack.last().cloned();
        let task = self.update_inner(message);
        if !self.hud_mounted() {
            self.snap_layout.clear();
        }
        if self.route != route_before {
            self.route_epoch = self.route_epoch.wrapping_add(1);
            self.route_dir = route_direction(back_target.as_ref(), &self.route);
        }
        let notice_task = self.sync_notice_hud();
        let mounted = self.hud_mounted();
        let reduce_motion = self.effective_reduce_motion();
        let mut hud_tasks = Vec::new();
        for source in [HudSource::Toast, HudSource::Notice] {
            let Some(life) = self.hud_life_mut(source) else {
                continue;
            };
            life.set_reduce_motion(reduce_motion);
            if reduce_motion && life.is_fading() {
                // Reduce Motion interrupts a fade: the message is gone, no redraw queued.
                self.remove_hud(source);
            } else if let Some(delay) = life.set_mounted(mounted, Instant::now()) {
                hud_tasks.push(schedule_hud(life.ticket(source, HudPhase::Expire), delay));
            }
        }
        if notice_task.units() == 0 && hud_tasks.is_empty() {
            task
        } else {
            Task::batch([task, notice_task].into_iter().chain(hud_tasks))
        }
    }

    fn update_inner(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Navigate(route) => {
                self.clear_overlay_and_draft();
                if self.route != route {
                    tracing::info!(?route, "navigated view");
                    self.nav_stack.clear();
                    let previous_route = std::mem::replace(&mut self.route, route.clone());
                    self.cancel_active_route_view_work(&previous_route);
                    return match route {
                        Route::Home
                        | Route::Search
                        | Route::Collections
                        | Route::Tag(_)
                        | Route::Uploader(_) => self.ensure_route_loaded(route),
                        Route::Settings => {
                            self.settings_active_section = "settings-backdrop-acrylic";
                            self.request_cache_stats()
                        }
                        Route::Detail(_) | Route::Account => Task::none(),
                    };
                }
                Task::none()
            }
            Message::SettingsScrolled => {
                iced::advanced::widget::operate(views::settings::visible_section())
                    .map(Message::SettingsSectionVisible)
            }
            Message::SettingsSectionVisible(target) => {
                if self.route == Route::Settings {
                    self.settings_active_section = target;
                }
                Task::none()
            }
            Message::SettingsJump(target) => {
                let navigation = self.update_inner(Message::Navigate(Route::Settings));
                self.settings_active_section = target;
                let show = operation::focus(Id::new(target)).chain(
                    iced::advanced::widget::operate(crate::widgets::focus::reveal_focused()),
                );
                Task::batch([navigation, show])
            }
            Message::UsernameChanged(value) => {
                self.username_input = value;
                self.sign_in_error = None;
                Task::none()
            }
            Message::ApiKeyChanged(value) => {
                self.api_key_input = SecretString::new(value);
                self.sign_in_error = None;
                Task::none()
            }
            Message::SubmitSignIn => {
                if self.sign_in_in_flight.is_some() {
                    return Task::none();
                }
                self.sign_in_error = None;
                if !self.session.can_sign_in() {
                    self.session.set_notice(Some(SessionNotice::error(
                        SignInError::StorageUnavailable.to_string(),
                    )));
                    return Task::none();
                }
                let op_id = self.allocate_op_id();

                let username = self.username_input.clone();
                let api_key = self.api_key_input.clone();
                let start_scope = self.session.scope();
                let scope = start_scope.clone();
                let client = Arc::clone(&self.client);

                let (task, handle) =
                    Task::perform(
                        async move {
                            probe_sign_in(client.as_ref(), username, api_key, start_scope).await
                        },
                        move |result| Message::SignInProbeFinished { op_id, result },
                    )
                    .abortable();
                self.sign_in_in_flight = Some(InFlight {
                    id: op_id,
                    scope,
                    handle: handle.abort_on_drop(),
                });
                task
            }
            Message::SignInProbeFinished { op_id, result } => {
                let previous = self.session.scope();
                if !self
                    .sign_in_in_flight
                    .as_ref()
                    .is_some_and(|op| op.id == op_id && op.scope == previous)
                {
                    return Task::none();
                }
                self.sign_in_in_flight = None;
                // Clear typed secret input once the attempt settles.
                self.api_key_input = SecretString::new("");

                match result {
                    Ok(probe) => {
                        self.record_provider_ok();
                        match self.session.commit_sign_in(probe) {
                            Ok(SignInCommitOutcome::Applied { .. }) => {
                                self.username_input.clear();
                                return self
                                    .retire_changed_scope(&previous)
                                    .unwrap_or_else(Task::none);
                            }
                            Ok(SignInCommitOutcome::DiscardedStale) => {}
                            Err(err) => self.report_sign_in_error(err),
                        }
                    }
                    Err(err) => self.report_sign_in_error(err),
                }
                Task::none()
            }
            Message::RefreshAccount { reverify } => self.spawn_active_account_refresh(reverify),
            Message::AccountRefreshFinished { op_id, payload } => {
                let previous = self.session.scope();
                if self.refresh_in_flight.as_ref().is_some_and(|op| {
                    op.id == op_id && op.scope == payload.request_scope && op.scope == previous
                }) {
                    self.refresh_in_flight = None;
                    let prev_defaults = self.session.browse_defaults();
                    self.session.apply_refresh(payload);
                    if let Some(task) = self.retire_changed_scope(&previous) {
                        return task;
                    }
                    if self.collections.controller.sync_session(&self.session) {
                        self.collections.clear_items_work();
                    }
                    let next_defaults = self.session.browse_defaults();
                    if next_defaults != prev_defaults {
                        return self.apply_updated_browse_defaults(&next_defaults);
                    }
                }
                Task::none()
            }
            Message::SignOut => {
                self.cancel_sign_in();
                let previous = self.session.scope();
                self.session.logout();
                self.retire_changed_scope(&previous)
                    .unwrap_or_else(Task::none)
            }
            Message::SwitchAccount(target_id) => {
                let previous = self.session.scope();
                match self.session.switch_account(&target_id) {
                    Ok(_) => {
                        let scope_task = self.retire_changed_scope(&previous);
                        if let Some(scope_task) = scope_task {
                            let refresh_task = self.spawn_active_account_refresh(true);
                            Task::batch([scope_task, refresh_task])
                        } else {
                            Task::none()
                        }
                    }
                    Err(err) => {
                        self.session
                            .set_notice(Some(SessionNotice::error(err.to_string())));
                        Task::none()
                    }
                }
            }
            Message::SwitchToGuest => {
                let previous = self.session.scope();
                match self.session.switch_to_guest() {
                    Ok(_) => {
                        self.cancel_sign_in();
                        return self
                            .retire_changed_scope(&previous)
                            .unwrap_or_else(Task::none);
                    }
                    Err(err) => {
                        tracing::error!(reason = %err, "failed to switch to guest");
                        self.session.set_notice(Some(SessionNotice::error(
                            "Failed to update active session in local storage.",
                        )));
                    }
                }
                Task::none()
            }
            Message::ProxyModeSelected(mode) => {
                self.proxy_mode = mode;
                self.proxy_feedback = None;
                Task::none()
            }
            Message::ProxyUrlChanged(url) => {
                self.proxy_url_input = url;
                self.proxy_feedback = None;
                Task::none()
            }
            Message::ApplyProxy => {
                let desired = match self.proxy_mode {
                    ProxyModeChoice::System => ProxyConfig::System,
                    ProxyModeChoice::Direct => ProxyConfig::Direct,
                    ProxyModeChoice::Manual => ProxyConfig::Manual(self.proxy_url_input.clone()),
                };
                match self.session.update_proxy(&self.client, desired) {
                    Ok(applied) => {
                        if let ProxyConfig::Manual(normalized) = &applied {
                            self.proxy_url_input = normalized.clone();
                        }
                        self.proxy_feedback = Some((
                            false,
                            format!("Applied local proxy mode: {}.", applied.mode_str()),
                        ));
                    }
                    Err(err) => {
                        self.proxy_feedback = Some((true, err.to_string()));
                    }
                }
                Task::none()
            }
            Message::CacheCapInputChanged(input) => {
                self.cache_cap_input = input;
                self.cache_cap_feedback = None;
                Task::none()
            }
            Message::ApplyCacheCap => self.apply_cache_cap(),
            Message::CacheCapApplied {
                op_id,
                cap_bytes,
                result,
            } => self.finish_cache_cap(op_id, cap_bytes, result),
            Message::RefreshCacheStats => self.request_cache_stats(),
            Message::CacheStatsLoaded(result) => {
                match result {
                    Ok(stats) => self.cache_stats = Some(stats),
                    Err(err) => tracing::warn!(reason = %err, "could not read cache statistics"),
                }
                Task::none()
            }
            Message::OpenUpstreamSettings => {
                self.open_wallhaven_url(WALLHAVEN_SETTINGS_URL);
                Task::none()
            }
            Message::HomeSelectLatest => match self.home.controller.set_view(DiscoveryView::Latest)
            {
                Some(req) => self.reload_gallery(GalleryKind::Home, req),
                None => Task::none(),
            },
            Message::HomeSelectToplist => {
                let view = DiscoveryView::Toplist {
                    range: self.home_toplist_range,
                };
                match self.home.controller.set_view(view) {
                    Some(req) => self.reload_gallery(GalleryKind::Home, req),
                    None => Task::none(),
                }
            }
            Message::HomeSelectRandom => match self.home.controller.set_view(DiscoveryView::Random)
            {
                Some(req) => self.reload_gallery(GalleryKind::Home, req),
                None => Task::none(),
            },
            Message::HomeSelectTopRange(range) => {
                self.home_toplist_range = range;
                match self
                    .home
                    .controller
                    .set_view(DiscoveryView::Toplist { range })
                {
                    Some(req) => self.reload_gallery(GalleryKind::Home, req),
                    None => Task::none(),
                }
            }
            Message::HomeToggleSiteGaps => {
                self.home_site_gaps_expanded = !self.home_site_gaps_expanded;
                Task::none()
            }
            Message::ToggleCompactOptions => {
                self.compact_options_for = if self.compact_options_open() {
                    None
                } else {
                    Some(self.route.clone())
                };
                Task::none()
            }
            Message::SearchQueryChanged(query) => {
                self.search_query_input = query;
                Task::none()
            }
            Message::SearchSubmit => {
                if self.active_overlay == Some(ActiveOverlay::SearchFilters) {
                    self.apply_search_filters_draft()
                } else {
                    self.submit_search()
                }
            }
            Message::SearchClearFilters => self.clear_search_filters(),
            Message::SearchClear => {
                if self.active_overlay == Some(ActiveOverlay::SearchFilters)
                    && let Some(draft) = &mut self.search_filters_draft
                {
                    let defaults = self.session.browse_defaults();
                    draft.filters = DiscoveryFilters::from_defaults(&defaults);
                    draft.atleast_input.clear();
                    draft.resolutions_input = format_resolutions(&defaults.resolutions);
                    draft.ratios_input = format_ratios(&defaults.aspect_ratios);
                    draft.colors_input.clear();
                    draft.error = None;
                    Task::none()
                } else {
                    self.clear_search()
                }
            }
            Message::SearchToggleFiltersPanel => {
                if self.active_overlay == Some(ActiveOverlay::SearchFilters) {
                    self.dismiss_active_overlay()
                } else {
                    self.search_filters_draft = Some(self.seed_search_filters_draft());
                    self.active_overlay = Some(ActiveOverlay::SearchFilters);
                    self.search_filters_expanded = true;
                    self.overlay_trigger_focus_id = Some(self.search_filters_button_id.clone());
                    operation::focus(self.search_input_ids.atleast.clone())
                }
            }
            Message::SearchToggleCategory(category) => {
                if self.active_overlay == Some(ActiveOverlay::SearchFilters)
                    && let Some(draft) = &mut self.search_filters_draft
                {
                    match category {
                        Category::General => {
                            draft.filters.categories.general = !draft.filters.categories.general;
                        }
                        Category::Anime => {
                            draft.filters.categories.anime = !draft.filters.categories.anime;
                        }
                        Category::People => {
                            draft.filters.categories.people = !draft.filters.categories.people;
                        }
                    }
                    draft.error = None;
                    Task::none()
                } else {
                    let mut filters = self.search.controller.filters().clone();
                    match category {
                        Category::General => {
                            filters.categories.general = !filters.categories.general;
                        }
                        Category::Anime => filters.categories.anime = !filters.categories.anime,
                        Category::People => filters.categories.people = !filters.categories.people,
                    }
                    self.apply_search_filters(filters)
                }
            }
            Message::SearchTogglePurity(purity) => {
                if self.active_overlay == Some(ActiveOverlay::SearchFilters)
                    && let Some(draft) = &mut self.search_filters_draft
                {
                    draft.filters.purity = toggle_purity_mask(draft.filters.purity, purity);
                    draft.error = None;
                    Task::none()
                } else {
                    let mut filters = self.search.controller.filters().clone();
                    filters.purity = toggle_purity_mask(filters.purity, purity);
                    self.apply_search_filters(filters)
                }
            }
            Message::SearchSelectSorting(sorting) => {
                if self.active_overlay == Some(ActiveOverlay::SearchFilters)
                    && let Some(draft) = &mut self.search_filters_draft
                {
                    draft.filters.sorting = Some(sorting);
                    if sorting == Sorting::Toplist && draft.filters.top_range.is_none() {
                        draft.filters.top_range =
                            Some(self.session.browse_defaults().toplist_range);
                    }
                    draft.error = None;
                    Task::none()
                } else {
                    let mut filters = self.search.controller.filters().clone();
                    filters.sorting = Some(sorting);
                    if sorting == Sorting::Relevance
                        && !self.search.controller.terms().supports_relevance()
                    {
                        if self.search_query_input == self.search.controller.terms().render()
                            || self.search_query_input.trim().is_empty()
                        {
                            return Task::batch([
                                self.show_toast(
                                    HudLevel::Info,
                                    "Enter a query to sort by relevance",
                                ),
                                operation::focus(self.search_input_ids.query.clone()),
                            ]);
                        }
                        return self.submit_search_with_filters(&filters);
                    }
                    if sorting == Sorting::Toplist && filters.top_range.is_none() {
                        filters.top_range = Some(self.session.browse_defaults().toplist_range);
                    }
                    self.apply_search_filters(filters)
                }
            }
            Message::SearchSelectOrder(order) => {
                if self.active_overlay == Some(ActiveOverlay::SearchFilters)
                    && let Some(draft) = &mut self.search_filters_draft
                {
                    draft.filters.order = Some(order);
                    draft.error = None;
                    Task::none()
                } else {
                    let mut filters = self.search.controller.filters().clone();
                    filters.order = Some(order);
                    self.apply_search_filters(filters)
                }
            }
            Message::SearchSelectTopRange(range) => {
                if self.active_overlay == Some(ActiveOverlay::SearchFilters)
                    && let Some(draft) = &mut self.search_filters_draft
                {
                    draft.filters.top_range = Some(range);
                    if draft.filters.sorting.is_none() {
                        draft.filters.sorting = Some(Sorting::Toplist);
                    }
                    draft.error = None;
                    Task::none()
                } else {
                    let mut filters = self.search.controller.filters().clone();
                    filters.top_range = Some(range);
                    if filters.sorting.is_none() {
                        filters.sorting = Some(Sorting::Toplist);
                    }
                    self.apply_search_filters(filters)
                }
            }
            Message::SearchAtleastChanged(value) => {
                if self.active_overlay == Some(ActiveOverlay::SearchFilters)
                    && let Some(draft) = &mut self.search_filters_draft
                {
                    if !value.trim().is_empty() {
                        draft.resolutions_input.clear();
                    }
                    draft.atleast_input = value;
                    draft.error = None;
                } else {
                    if !value.trim().is_empty() {
                        self.search_resolutions_input.clear();
                    }
                    self.search_atleast_input = value;
                    self.search_filter_error = None;
                }
                Task::none()
            }
            Message::SearchResolutionsChanged(value) => {
                if self.active_overlay == Some(ActiveOverlay::SearchFilters)
                    && let Some(draft) = &mut self.search_filters_draft
                {
                    if !value.trim().is_empty() {
                        draft.atleast_input.clear();
                    }
                    draft.resolutions_input = value;
                    draft.error = None;
                } else {
                    if !value.trim().is_empty() {
                        self.search_atleast_input.clear();
                    }
                    self.search_resolutions_input = value;
                    self.search_filter_error = None;
                }
                Task::none()
            }
            Message::SearchRatiosChanged(value) => {
                if self.active_overlay == Some(ActiveOverlay::SearchFilters)
                    && let Some(draft) = &mut self.search_filters_draft
                {
                    draft.ratios_input = value;
                    draft.error = None;
                } else {
                    self.search_ratios_input = value;
                    self.search_filter_error = None;
                }
                Task::none()
            }
            Message::SearchColorsChanged(value) => {
                if self.active_overlay == Some(ActiveOverlay::SearchFilters)
                    && let Some(draft) = &mut self.search_filters_draft
                {
                    draft.colors_input = value;
                    draft.error = None;
                } else {
                    self.search_colors_input = value;
                    self.search_filter_error = None;
                }
                Task::none()
            }
            Message::GalleryRefresh(kind) => {
                let warm = !self.gallery_items(kind).is_empty();
                let fetch = match kind {
                    GalleryKind::Home | GalleryKind::Search => {
                        let req = if warm {
                            self.gallery_mut(kind).prepare_warm_refresh();
                            self.gallery_mut(kind).controller.refresh_keeping_warm()
                        } else {
                            self.gallery_mut(kind).controller.refresh()
                        };
                        if kind == GalleryKind::Search
                            && let Some(context) = &mut self.similarity_context
                            && context.scope == req.scope
                        {
                            context.generation = req.generation;
                            context.denied = false;
                        }
                        if warm {
                            self.spawn_page_request(kind, req)
                        } else {
                            self.reload_gallery(kind, req)
                        }
                    }
                    GalleryKind::Collections => {
                        if !warm {
                            if let Some(req) = self.collections.controller.refresh_items() {
                                self.reload_collections_items(req)
                            } else {
                                Task::none()
                            }
                        } else if let Some(req) =
                            self.collections.controller.refresh_items_keeping_warm()
                        {
                            self.collections.prepare_items_warm_refresh();
                            self.spawn_collection_items_request(req)
                        } else {
                            Task::none()
                        }
                    }
                    GalleryKind::Tag => {
                        if !warm {
                            if let Some(reqs) = self.tag.controller.refresh() {
                                self.reload_tag_all(reqs)
                            } else {
                                Task::none()
                            }
                        } else if let Some(reqs) = self.tag.controller.refresh_keeping_warm() {
                            self.tag.prepare_items_warm_refresh();
                            let meta_task = self.spawn_tag_metadata_request(reqs.metadata);
                            let page_task = self.spawn_tag_page_request(reqs.page);
                            Task::batch([meta_task, page_task])
                        } else {
                            Task::none()
                        }
                    }
                    GalleryKind::Uploader => {
                        if !warm {
                            if let Some(req) = self.uploader.controller.refresh() {
                                self.reload_uploader_items(req)
                            } else {
                                Task::none()
                            }
                        } else if let Some(req) = self.uploader.controller.refresh_keeping_warm() {
                            self.uploader.prepare_warm_refresh();
                            self.spawn_uploader_page_request(req)
                        } else {
                            Task::none()
                        }
                    }
                };
                if warm && self.active_gallery_kind() == Some(kind) {
                    Task::batch([fetch, self.sync_gallery_thumbnails(kind)])
                } else {
                    fetch
                }
            }
            Message::GalleryRetry(kind) => match kind {
                GalleryKind::Home | GalleryKind::Search => {
                    if kind == GalleryKind::Search
                        && let Some(ctx) = &mut self.similarity_context
                        && ctx.scope == self.session.scope()
                        && ctx.generation == self.search.controller.generation()
                    {
                        ctx.denied = false;
                    }
                    let Some(req) = self.gallery_mut(kind).controller.retry() else {
                        return Task::none();
                    };
                    self.spawn_page_request(kind, req)
                }
                GalleryKind::Collections => {
                    let Some(req) = self.collections.controller.retry_items() else {
                        return Task::none();
                    };
                    self.spawn_collection_items_request(req)
                }
                GalleryKind::Tag => {
                    let Some(req) = self.tag.controller.retry_items() else {
                        return Task::none();
                    };
                    self.spawn_tag_page_request(req)
                }
                GalleryKind::Uploader => {
                    let Some(req) = self.uploader.controller.retry() else {
                        return Task::none();
                    };
                    self.spawn_uploader_page_request(req)
                }
            },
            Message::GallerySelectTile { kind, index } => {
                if let Some(wallpaper) = self.gallery_items(kind).get(index).cloned() {
                    self.set_gallery_selected(kind, Some(index));
                    if self.inspector_visible(kind) {
                        return self.maybe_spawn_inspector_fetch(kind);
                    }
                    let current = self.route.clone();
                    self.push_nav_stack(current);
                    return self.open_detail(wallpaper.id.clone(), Some(wallpaper), kind);
                }
                Task::none()
            }
            Message::GalleryOpenTile { kind, index } => {
                if let Some(wallpaper) = self.gallery_items(kind).get(index).cloned() {
                    self.set_gallery_selected(kind, Some(index));
                    let current = self.route.clone();
                    self.push_nav_stack(current);
                    return self.open_detail(wallpaper.id.clone(), Some(wallpaper), kind);
                }
                Task::none()
            }
            Message::BareShortcut(key) => {
                if let Some(overlay) = self.active_overlay {
                    // A modal sheet owns the keyboard: bare keys never reach the page beneath
                    // it, and a stray `?` must not wipe an unapplied filter draft. `?` only
                    // closes Shortcut Help itself.
                    if key == BareShortcut::Help && overlay == ActiveOverlay::ShortcutHelp {
                        return self.dismiss_active_overlay();
                    }
                    return Task::none();
                }
                self.update(match key {
                    BareShortcut::QuickLook => Message::GalleryOpenQuickLook,
                    BareShortcut::StepPrev => Message::DetailStepPrev,
                    BareShortcut::StepNext => Message::DetailStepNext,
                    BareShortcut::ActualPixels => Message::DetailToggleActualPixels,
                    BareShortcut::Help => Message::OpenShortcutHelp,
                })
            }
            Message::GalleryOpenQuickLook => {
                if matches!(self.route, Route::Detail(_)) {
                    return self.detail_back();
                }
                if let Some(kind) = self.active_gallery_kind() {
                    let items = self.gallery_items(kind);
                    if let Some(idx) = self
                        .gallery_selected(kind)
                        .filter(|&i| i < items.len())
                        .or_else(|| (!items.is_empty()).then_some(0))
                        && let Some(wallpaper) = items.get(idx).cloned()
                    {
                        self.set_gallery_selected(kind, Some(idx));
                        let current = self.route.clone();
                        self.push_nav_stack(current);
                        return self.open_detail(wallpaper.id.clone(), Some(wallpaper), kind);
                    }
                }
                Task::none()
            }
            Message::GalleryHoverEnter { kind, index } => {
                self.hovered_tile = Some((kind, index));
                let now = Instant::now();
                self.hover_anim_now = now;
                if self.effective_reduce_motion() {
                    self.hover_anim.go_mut(false, now);
                } else {
                    self.hover_anim.go_mut(true, now);
                }
                Task::none()
            }
            Message::GalleryHoverExit { kind, index } => {
                if self.hovered_tile == Some((kind, index)) {
                    self.hovered_tile = None;
                    let now = Instant::now();
                    self.hover_anim_now = now;
                    self.hover_anim.go_mut(false, now);
                }
                Task::none()
            }
            Message::GalleryScrolled {
                kind,
                offset_y,
                viewport_width,
                viewport_height,
                content_height,
            } => {
                let near_bottom = {
                    let metrics = self.gallery_metrics_mut(kind);
                    metrics.update_scroll(offset_y, viewport_width, viewport_height);
                    let len = self.gallery_items(kind).len();
                    self.gallery_metrics(kind)
                        .is_near_bottom(len, Some(content_height))
                };
                let next_task = if near_bottom {
                    self.spawn_next_gallery_page(kind)
                } else {
                    None
                };
                let thumb_task = self.sync_gallery_thumbnails(kind);
                match next_task {
                    Some(page_task) => Task::batch([thumb_task, page_task]),
                    None => thumb_task,
                }
            }
            Message::DiscoveryPageLoaded { kind, response } => {
                let response = *response;
                let resp_generation = response.generation;
                let resp_scope = response.scope.clone();
                let resp_page = response.page;
                let previous = self.session.scope();
                let outcome = match kind {
                    GalleryKind::Home => self
                        .home
                        .controller
                        .apply_response(&mut self.session, response),
                    GalleryKind::Search => self
                        .search
                        .controller
                        .apply_response(&mut self.session, response),
                    GalleryKind::Collections | GalleryKind::Tag | GalleryKind::Uploader => {
                        return Task::none();
                    }
                };
                match outcome {
                    ApplyOutcome::Stale => Task::none(),
                    ApplyOutcome::Revoked(_) => self
                        .retire_changed_scope(&previous)
                        .unwrap_or_else(Task::none),
                    ApplyOutcome::Applied { .. } => {
                        self.record_provider_ok();
                        if kind == GalleryKind::Search
                            && let Some(ctx) = &mut self.similarity_context
                            && ctx.scope == resp_scope
                            && ctx.generation == resp_generation
                        {
                            ctx.denied = false;
                        }
                        let scroll = if resp_page == 1 {
                            self.prune_gallery_after_page_one(kind)
                        } else {
                            Task::none()
                        };
                        if self
                            .gallery(kind)
                            .page_in_flight
                            .as_ref()
                            .is_some_and(|op| {
                                op.generation == resp_generation
                                    && op.scope == resp_scope
                                    && op.page == resp_page
                            })
                        {
                            self.gallery_mut(kind).page_in_flight = None;
                        }
                        if self.active_gallery_kind() == Some(kind) {
                            Task::batch([scroll, self.sync_gallery_thumbnails(kind)])
                        } else {
                            scroll
                        }
                    }
                    ApplyOutcome::Failed(err) => {
                        self.record_provider_error(&err);
                        if kind == GalleryKind::Search
                            && err == ProviderError::Forbidden
                            && let Some(ctx) = &mut self.similarity_context
                            && ctx.scope == resp_scope
                            && ctx.generation == resp_generation
                        {
                            ctx.denied = true;
                        }
                        if self
                            .gallery(kind)
                            .page_in_flight
                            .as_ref()
                            .is_some_and(|op| {
                                op.generation == resp_generation
                                    && op.scope == resp_scope
                                    && op.page == resp_page
                            })
                        {
                            self.gallery_mut(kind).page_in_flight = None;
                        }
                        Task::none()
                    }
                }
            }
            Message::ThumbnailLoaded {
                kind,
                attempt,
                generation,
                scope,
                id,
                result,
            } => {
                let current_scope = self.session.scope();
                let offline = self.connectivity == CacheConnectivity::Offline;
                let (target_generation, thumbnails) =
                    self.gallery_generation_and_thumbnails_mut(kind);
                match apply_thumbnail_loaded(
                    &current_scope,
                    target_generation,
                    ThumbnailDelivery {
                        attempt,
                        generation,
                        scope,
                        id,
                        offline,
                        result,
                    },
                    thumbnails,
                ) {
                    ThumbnailApplyEffect::Loaded(source) => {
                        if source == ImageSource::Network {
                            self.record_provider_ok();
                        }
                        // New pixels just became resident: enforce the byte budget now rather
                        // than waiting for the next scroll.
                        self.enforce_thumbnail_budget(kind);
                    }
                    ThumbnailApplyEffect::Failed(ImagePipelineError::Provider(err)) => {
                        self.record_provider_error(&err);
                    }
                    ThumbnailApplyEffect::Ignored
                    | ThumbnailApplyEffect::CancelledOrScopeChanged
                    | ThumbnailApplyEffect::Failed(_) => {}
                }
                Task::none()
            }
            Message::RetryThumbnail { kind, id } => {
                let (_, thumbnails) = self.gallery_generation_and_thumbnails_mut(kind);
                let should_retry =
                    matches!(thumbnails.get(&id), Some(ThumbnailEntry::Failed { .. }));
                if should_retry {
                    thumbnails.remove(&id);
                    return self.sync_gallery_thumbnails(kind);
                }
                Task::none()
            }
            Message::OpenUnsupportedFeature(feature) => {
                self.open_wallhaven_url(feature.hand_off().url);
                Task::none()
            }
            Message::OpenSiteGap(action) => {
                self.open_wallhaven_url(action.hand_off().url);
                Task::none()
            }
            Message::WindowResized(size) => {
                self.window_minimized = size_is_minimized(size);
                let reflow =
                    if size == Size::new(self.layout.window_width, self.layout.window_height) {
                        Task::none()
                    } else {
                        self.handle_window_resized(size)
                    };
                Task::batch([reflow, self.query_window_maximized()])
            }
            Message::WindowRescaled(id) => Task::batch([
                iced::window::size(id).map(Message::WindowResized),
                iced::window::scale_factor(id).map(Message::WindowScaleFactor),
            ]),
            Message::WindowMaximizedChanged { id, maximized } => {
                if self.window_id == Some(id) {
                    self.window_maximized = maximized;
                }
                Task::none()
            }
            Message::FocusNext => operation::focus_next()
                .chain(iced::advanced::widget::operate(
                    crate::widgets::focus::reveal_focused(),
                ))
                .chain(self.hud_focus_probe()),
            Message::FocusPrevious => operation::focus_previous()
                .chain(iced::advanced::widget::operate(
                    crate::widgets::focus::reveal_focused(),
                ))
                .chain(self.hud_focus_probe()),
            Message::FocusSearchShortcut => {
                if self.detail.as_ref().is_some_and(|detail| {
                    matches!(
                        detail.download,
                        DetailDownloadState::PickingLocation { .. }
                            | DetailDownloadState::Downloading { .. }
                    )
                }) {
                    return Task::none();
                }
                self.clear_overlay_and_draft();
                let nav_task = if self.route != Route::Search {
                    self.nav_stack.clear();
                    self.clear_detail();
                    let previous_route = std::mem::replace(&mut self.route, Route::Search);
                    self.cancel_active_route_view_work(&previous_route);
                    self.ensure_route_loaded(Route::Search)
                } else {
                    Task::none()
                };
                let focus_task = operation::focus(self.search_input_ids.query.clone());
                if nav_task.units() == 0 {
                    focus_task
                } else {
                    Task::batch([nav_task, focus_task])
                }
            }
            Message::EscapePressed { captured } => {
                if self.active_overlay.is_some() || self.search_filters_expanded {
                    self.dismiss_active_overlay()
                } else if !captured && matches!(self.route, Route::Detail(_)) {
                    self.detail_back()
                } else {
                    Task::none()
                }
            }
            Message::ToggleCompactMenu => {
                if self.active_overlay == Some(ActiveOverlay::CompactMenu) {
                    self.dismiss_active_overlay()
                } else {
                    self.clear_overlay_and_draft();
                    self.active_overlay = Some(ActiveOverlay::CompactMenu);
                    self.overlay_trigger_focus_id =
                        Some(self.header_ids.compact_menu_button.clone());
                    let focus =
                        if !self.layout.sidebar_visible && self.layout.show_settings_in_menu() {
                            &self.header_ids.compact_menu_settings
                        } else {
                            &self.header_ids.compact_menu_close
                        };
                    operation::focus(focus.clone())
                }
            }
            Message::DismissOverlay => self.dismiss_active_overlay(),
            Message::RuntimeGalleryKey(key) => {
                if self.active_overlay.is_some() {
                    return Task::none();
                }
                if matches!(self.route, Route::Detail(_)) {
                    return match key {
                        GridKey::Left => self.step_detail(-1),
                        GridKey::Right => self.step_detail(1),
                        _ => Task::none(),
                    };
                }
                match self.active_gallery_kind() {
                    Some(kind) => {
                        let focus_id = self.gallery_focus_id(kind).clone();
                        operation::is_focused(focus_id).map(move |gallery_focused| {
                            Message::GalleryFocusChecked {
                                kind,
                                key,
                                gallery_focused,
                            }
                        })
                    }
                    None => Task::none(),
                }
            }
            Message::GalleryFocusChecked {
                kind,
                key,
                gallery_focused,
            } => {
                if gallery_focused
                    && self.active_overlay.is_none()
                    && self.active_gallery_kind() == Some(kind)
                {
                    self.apply_gallery_key(kind, key)
                } else {
                    Task::none()
                }
            }
            Message::DetailBack => self.detail_back(),
            Message::DetailStepPrev => self.step_detail(-1),
            Message::DetailStepNext => self.step_detail(1),
            Message::DetailToggleActualPixels => {
                if matches!(self.route, Route::Detail(_)) {
                    self.detail_actual_pixels = !self.detail_actual_pixels;
                }
                Task::none()
            }
            Message::DetailToggleWebTools => {
                self.detail_web_tools_expanded = !self.detail_web_tools_expanded;
                Task::none()
            }
            Message::DetailSearchColor(hex) => self.open_search_with_color(hex),
            Message::DetailRetryMetadata => self.retry_detail_metadata(),
            Message::DetailMetadataLoaded {
                op_id,
                scope,
                id,
                result,
            } => {
                let matches_in_flight = self.detail.as_ref().is_some_and(|d| {
                    d.wallpaper_id == id
                        && matches!(
                            &d.metadata,
                            DetailMetadataState::Loading { op_id: active_op, .. }
                                if *active_op == op_id
                        )
                });
                if !matches_in_flight {
                    return Task::none();
                }
                let previous = self.session.scope();
                match self.session.handle_provider_result(&scope, *result) {
                    ScopedResponse::Stale => Task::none(),
                    ScopedResponse::Revoked(_) => self
                        .retire_changed_scope(&previous)
                        .unwrap_or_else(Task::none),
                    ScopedResponse::Ready(Ok(wallpaper)) => {
                        self.record_provider_ok();
                        self.cache_inspector_wallpaper(wallpaper.clone());
                        if let Some(detail) = &mut self.detail {
                            detail.metadata = DetailMetadataState::Loaded(Box::new(wallpaper));
                        }
                        self.spawn_detail_preview(false)
                    }
                    ScopedResponse::Ready(Err(error)) => {
                        self.record_provider_error(&error);
                        if let Some(detail) = &mut self.detail {
                            let summary = detail.wallpaper().cloned();
                            detail.metadata = DetailMetadataState::Failed { summary, error };
                        }
                        Task::none()
                    }
                }
            }
            Message::InspectorMetadataLoaded {
                op_id,
                scope,
                id,
                result,
            } => {
                let matches_in_flight =
                    self.inspector_in_flight
                        .as_ref()
                        .is_some_and(|(active_id, op)| {
                            *active_id == id && op.id == op_id && op.scope == scope
                        });
                if !matches_in_flight {
                    return Task::none();
                }
                self.inspector_in_flight = None;
                let previous = self.session.scope();
                match self.session.handle_provider_result(&scope, *result) {
                    ScopedResponse::Stale => Task::none(),
                    ScopedResponse::Revoked(_) => self
                        .retire_changed_scope(&previous)
                        .unwrap_or_else(Task::none),
                    ScopedResponse::Ready(Ok(wallpaper)) => {
                        self.record_provider_ok();
                        self.inspector_error = None;
                        self.cache_inspector_wallpaper(wallpaper);
                        Task::none()
                    }
                    ScopedResponse::Ready(Err(error)) => {
                        self.record_provider_error(&error);
                        // Keep the failure scoped to this wallpaper so the Inspector shows it
                        // (with Retry) instead of pretending the metadata was simply empty.
                        self.inspector_error = Some((id, error.user_message()));
                        Task::none()
                    }
                }
            }
            Message::GalleryLoadMore(kind) => self
                .spawn_next_gallery_page(kind)
                .unwrap_or_else(Task::none),
            Message::InspectorRetryMetadata => {
                self.inspector_error = None;
                match self.active_gallery_kind() {
                    Some(kind) => self.maybe_spawn_inspector_fetch(kind),
                    None => Task::none(),
                }
            }
            Message::DetailPreviewLoaded {
                op_id,
                scope,
                id,
                fallback_used,
                result,
            } => {
                if scope != self.session.scope() {
                    return Task::none();
                }
                let matches_in_flight = self.detail.as_ref().is_some_and(|d| {
                    d.wallpaper_id == id
                        && matches!(
                            &d.preview,
                            DetailPreviewState::Loading {
                                op_id: active_op,
                                scope: active_scope,
                                ..
                            } if *active_op == op_id && *active_scope == scope
                        )
                });
                if !matches_in_flight {
                    return Task::none();
                }
                match result {
                    Ok(loaded) => {
                        if loaded.source == ImageSource::Network {
                            self.record_provider_ok();
                        }
                        let stale = loaded.stale || self.connectivity == CacheConnectivity::Offline;
                        let blur_task = if !self.effective_reduce_motion() {
                            self.spawn_blurred_backdrop_for_detail(loaded.handle.clone(), id)
                        } else {
                            Task::none()
                        };
                        if let Some(detail) = &mut self.detail {
                            detail.preview = DetailPreviewState::Loaded {
                                handle: loaded.handle,
                                stale,
                                fallback_used,
                            };
                        }
                        blur_task
                    }
                    Err(ImagePipelineError::Cancelled | ImagePipelineError::ScopeChanged) => {
                        if let Some(detail) = &mut self.detail {
                            detail.preview = DetailPreviewState::Idle;
                        }
                        Task::none()
                    }
                    Err(err) if !fallback_used && is_preview_budget_error(&err) => {
                        self.spawn_detail_preview(true)
                    }
                    Err(err) => {
                        if let ImagePipelineError::Provider(provider_err) = &err {
                            self.record_provider_error(provider_err);
                        }
                        if let Some(detail) = &mut self.detail {
                            detail.preview = DetailPreviewState::Failed {
                                message: thumbnail_error_message(&err),
                            };
                        }
                        Task::none()
                    }
                }
            }
            Message::DetailBackdropBlurReady {
                op_id: _,
                scope,
                id,
                handle,
            } => {
                if scope == self.session.scope()
                    && let Some(detail) = &mut self.detail
                    && detail.wallpaper_id == id
                {
                    detail.blurred_backdrop = Some(handle);
                }
                Task::none()
            }
            Message::DetailRetryPreview => self.spawn_detail_preview(false),
            Message::DetailSelectTag { id, name } => self.open_tag_route(id, Some(name)),
            Message::DetailSelectUploader(username) => self.open_uploader_route(&username),
            Message::DetailMoreLikeThis(id) => {
                let query = QueryToken::like(id.as_str())
                    .map(|token| token.render())
                    .unwrap_or_else(|_| format!("like:{}", id.as_str()));
                let task = self.open_search_with_query(query);
                self.similarity_context = Some(SimilarityContext {
                    wallpaper_id: id,
                    scope: self.session.scope(),
                    generation: self.search.controller.generation(),
                    denied: false,
                });
                task
            }
            Message::SearchOpenSimilarWallpaperHandOff(id) => {
                match DetailUnsupportedAction::ImageSimilar.wallpaper_url(&id) {
                    Ok(url) => self.open_wallhaven_url(&url),
                    Err(err) => {
                        self.session.set_notice(Some(SessionNotice::warning(err)));
                    }
                }
                Task::none()
            }
            Message::DetailCopyLink { target, url } => {
                let notice = format!("Copied {} to clipboard.", target.label());
                // Inline feedback belongs to the visible Detail route; a headless Detail state
                // (an Inspector save) is invisible, so the toast carries the confirmation.
                let inline = matches!(self.route, Route::Detail(_))
                    .then_some(self.detail.as_mut())
                    .flatten();
                if let Some(detail) = inline {
                    detail.copy_feedback = Some(notice.clone());
                    iced::clipboard::write(url)
                } else {
                    let expiry = self.show_toast(HudLevel::Info, notice);
                    Task::batch([iced::clipboard::write(url), expiry])
                }
            }
            Message::DetailOpenHandOff(action) => {
                if let Some(detail) = &self.detail {
                    match action.wallpaper_url(&detail.wallpaper_id) {
                        Ok(url) => self.open_wallhaven_url(&url),
                        Err(err) => {
                            self.session.set_notice(Some(SessionNotice::warning(err)));
                        }
                    }
                }
                Task::none()
            }
            Message::DetailOpenTagModerationHandOff => {
                if let Some(detail) = &self.detail {
                    match ProfileTagUnsupportedAction::tag_moderation_url(&detail.wallpaper_id) {
                        Ok(url) => self.open_wallhaven_url(&url),
                        Err(err) => {
                            self.session.set_notice(Some(SessionNotice::warning(err)));
                        }
                    }
                }
                Task::none()
            }
            Message::DetailDownloadOriginal => self.start_detail_or_inspector_save_dialog(),
            Message::DetailSavePathPicked {
                op_id,
                scope,
                id,
                path,
            } => self.start_detail_download(op_id, scope, id, path),
            Message::DetailDownloadProgress {
                op_id,
                scope,
                id,
                bytes_written,
                total_bytes,
            } => {
                if scope != self.session.scope() {
                    return Task::none();
                }
                if let Some(detail) = &mut self.detail
                    && detail.wallpaper_id == id
                    && let DetailDownloadState::Downloading {
                        op_id: active_op,
                        scope: active_scope,
                        bytes_written: current_written,
                        total_bytes: current_total,
                        ..
                    } = &mut detail.download
                    && *active_op == op_id
                    && *active_scope == scope
                {
                    *current_written = bytes_written;
                    *current_total = total_bytes;
                } else if let Some(save) = self
                    .background_saves
                    .iter_mut()
                    .find(|save| save.op_id == op_id && save.scope == scope && save.id == id)
                {
                    save.bytes_written = bytes_written;
                    save.total_bytes = total_bytes;
                }
                Task::none()
            }
            Message::DetailDownloadFinished {
                op_id,
                scope,
                id,
                result,
            } => {
                if scope != self.session.scope() {
                    return Task::none();
                }
                if let Some(pos) = self
                    .background_saves
                    .iter()
                    .position(|s| s.op_id == op_id && s.scope == scope && s.id == id)
                {
                    let save = self.background_saves.remove(pos);
                    return self.finish_save(id, Some(save.target), result);
                }
                let matches_downloading = self.detail.as_ref().is_some_and(|d| {
                    d.wallpaper_id == id
                        && matches!(
                            &d.download,
                            DetailDownloadState::Downloading {
                                op_id: active_op,
                                scope: active_scope,
                                ..
                            } if *active_op == op_id && *active_scope == scope
                        )
                });
                if !matches_downloading {
                    return Task::none();
                }
                self.finish_save(id, None, result)
            }
            Message::DetailCancelDownload => {
                self.cancel_detail_download();
                if matches!(self.route, Route::Detail(_)) {
                    operation::focus(self.detail_save_focus_id.clone())
                } else {
                    self.clear_detail();
                    Task::none()
                }
            }
            Message::DetailOpenFavoriteHandOff => {
                if let Some(detail) = &self.detail {
                    match CollectionUnsupportedAction::favorite_url(&detail.wallpaper_id) {
                        Ok(url) => self.open_wallhaven_url(&url),
                        Err(err) => {
                            self.session.set_notice(Some(SessionNotice::warning(err)));
                        }
                    }
                }
                Task::none()
            }
            Message::CollectionsSelectOwn(collection_id) => {
                match self
                    .collections
                    .controller
                    .select_own_collection(collection_id)
                {
                    Ok(req) => self.reload_collections_items(req),
                    Err(_) => {
                        self.collections.clear_items_work();
                        Task::none()
                    }
                }
            }
            Message::CollectionsUsernameChanged(username) => {
                self.collections_username_input = username;
                self.collections_username_error = None;
                Task::none()
            }
            Message::CollectionsLoadUser => {
                let input = self.collections_username_input.clone();
                match self.collections.controller.load_user_collections(&input) {
                    Ok(req) => {
                        self.collections_username_error = None;
                        if self.collections.controller.selected_collection().is_none() {
                            self.collections.clear_items_work();
                        }
                        self.spawn_collection_list_request(req)
                    }
                    Err(err) => {
                        self.collections_username_error = Some(err.to_string());
                        Task::none()
                    }
                }
            }
            Message::CollectionsRetryUserList => {
                match self.collections.controller.retry_user_collections() {
                    Some(req) => self.spawn_collection_list_request(req),
                    None => Task::none(),
                }
            }
            Message::CollectionsUserListLoaded(response) => {
                let response = *response;
                let resp_gen = response.generation;
                let resp_scope = response.scope.clone();
                let previous = self.session.scope();
                match self
                    .collections
                    .controller
                    .apply_list_response(&mut self.session, response)
                {
                    CollectionListOutcome::Stale => Task::none(),
                    CollectionListOutcome::Revoked(_) => self
                        .retire_changed_scope(&previous)
                        .unwrap_or_else(Task::none),
                    CollectionListOutcome::Applied { .. } => {
                        self.record_provider_ok();
                        if self
                            .collections
                            .list_in_flight
                            .as_ref()
                            .is_some_and(|op| op.generation == resp_gen && op.scope == resp_scope)
                        {
                            self.collections.list_in_flight = None;
                        }
                        Task::none()
                    }
                    CollectionListOutcome::Failed(err) => {
                        self.record_provider_error(&err);
                        if self
                            .collections
                            .list_in_flight
                            .as_ref()
                            .is_some_and(|op| op.generation == resp_gen && op.scope == resp_scope)
                        {
                            self.collections.list_in_flight = None;
                        }
                        Task::none()
                    }
                }
            }
            Message::CollectionsSelectUserCollection(collection_id) => {
                match self
                    .collections
                    .controller
                    .select_user_collection(collection_id)
                {
                    Ok(req) => {
                        self.collections_username_error = None;
                        self.reload_collections_items(req)
                    }
                    Err(err) => {
                        self.collections.clear_items_work();
                        self.collections_username_error = Some(err.to_string());
                        Task::none()
                    }
                }
            }
            Message::CollectionsTogglePurity(purity) => {
                let next = toggle_purity_mask(self.collections.controller.purity(), purity);
                match self.collections.controller.set_purity(next) {
                    Some(req) => self.reload_collections_items(req),
                    None => Task::none(),
                }
            }
            Message::CollectionsItemsPageLoaded(response) => {
                let response = *response;
                let resp_generation = response.generation;
                let resp_scope = response.scope.clone();
                let resp_page = response.page;
                let previous = self.session.scope();
                let outcome = self
                    .collections
                    .controller
                    .apply_items_response(&mut self.session, response);
                match outcome {
                    ApplyOutcome::Stale => Task::none(),
                    ApplyOutcome::Revoked(_) => self
                        .retire_changed_scope(&previous)
                        .unwrap_or_else(Task::none),
                    ApplyOutcome::Applied { .. } => {
                        self.record_provider_ok();
                        let scroll = if resp_page == 1 {
                            self.prune_gallery_after_page_one(GalleryKind::Collections)
                        } else {
                            Task::none()
                        };
                        if self.collections.page_in_flight.as_ref().is_some_and(|op| {
                            op.generation == resp_generation
                                && op.scope == resp_scope
                                && op.page == resp_page
                        }) {
                            self.collections.page_in_flight = None;
                        }
                        if self.active_gallery_kind() == Some(GalleryKind::Collections) {
                            Task::batch([
                                scroll,
                                self.sync_gallery_thumbnails(GalleryKind::Collections),
                            ])
                        } else {
                            scroll
                        }
                    }
                    ApplyOutcome::Failed(err) => {
                        self.record_provider_error(&err);
                        if self.collections.page_in_flight.as_ref().is_some_and(|op| {
                            op.generation == resp_generation
                                && op.scope == resp_scope
                                && op.page == resp_page
                        }) {
                            self.collections.page_in_flight = None;
                        }
                        Task::none()
                    }
                }
            }
            Message::CollectionsOpenManageHandOff => {
                let username = self
                    .collections
                    .controller
                    .own_account()
                    .map(|a| a.username.as_str());
                let url = CollectionUnsupportedAction::manage_collections_url(username);
                self.open_wallhaven_url(&url);
                Task::none()
            }
            Message::TagBack => {
                let target = self.nav_stack.pop().unwrap_or(Route::Home);
                self.restore_route(target)
            }
            Message::TagRetryMetadata => match self.tag.controller.retry_metadata() {
                Some(req) => self.spawn_tag_metadata_request(req),
                None => Task::none(),
            },
            Message::TagMetadataLoaded(response) => {
                let response = *response;
                let resp_gen = response.generation;
                let resp_scope = response.scope.clone();
                let resp_tag_id = response.tag_id;
                let previous = self.session.scope();
                match self
                    .tag
                    .controller
                    .apply_metadata_response(&mut self.session, response)
                {
                    TagMetadataOutcome::Stale => Task::none(),
                    TagMetadataOutcome::Revoked(_) => self
                        .retire_changed_scope(&previous)
                        .unwrap_or_else(Task::none),
                    TagMetadataOutcome::Applied => {
                        self.record_provider_ok();
                        if self.tag.metadata_in_flight.as_ref().is_some_and(|op| {
                            op.generation == resp_gen
                                && op.scope == resp_scope
                                && op.tag_id == resp_tag_id
                        }) {
                            self.tag.metadata_in_flight = None;
                        }
                        Task::none()
                    }
                    TagMetadataOutcome::Failed(err) => {
                        self.record_provider_error(&err);
                        if self.tag.metadata_in_flight.as_ref().is_some_and(|op| {
                            op.generation == resp_gen
                                && op.scope == resp_scope
                                && op.tag_id == resp_tag_id
                        }) {
                            self.tag.metadata_in_flight = None;
                        }
                        Task::none()
                    }
                }
            }
            Message::TagPageLoaded(response) => {
                let response = *response;
                let resp_gen = response.generation;
                let resp_scope = response.scope.clone();
                let resp_page = response.page;
                let previous = self.session.scope();
                let outcome = self
                    .tag
                    .controller
                    .apply_page_response(&mut self.session, response);
                match outcome {
                    ApplyOutcome::Stale => Task::none(),
                    ApplyOutcome::Revoked(_) => self
                        .retire_changed_scope(&previous)
                        .unwrap_or_else(Task::none),
                    ApplyOutcome::Applied { .. } => {
                        self.record_provider_ok();
                        let scroll = if resp_page == 1 {
                            self.prune_gallery_after_page_one(GalleryKind::Tag)
                        } else {
                            Task::none()
                        };
                        if self.tag.page_in_flight.as_ref().is_some_and(|op| {
                            op.generation == resp_gen
                                && op.scope == resp_scope
                                && op.page == resp_page
                        }) {
                            self.tag.page_in_flight = None;
                        }
                        if self.active_gallery_kind() == Some(GalleryKind::Tag) {
                            Task::batch([scroll, self.sync_gallery_thumbnails(GalleryKind::Tag)])
                        } else {
                            scroll
                        }
                    }
                    ApplyOutcome::Failed(err) => {
                        self.record_provider_error(&err);
                        if self.tag.page_in_flight.as_ref().is_some_and(|op| {
                            op.generation == resp_gen
                                && op.scope == resp_scope
                                && op.page == resp_page
                        }) {
                            self.tag.page_in_flight = None;
                        }
                        Task::none()
                    }
                }
            }
            Message::TagTogglePurity(purity) => {
                let next = toggle_purity_mask(self.tag.controller.purity(), purity);
                match self.tag.controller.set_purity(next) {
                    Some(req) => self.reload_tag_items(req),
                    None => Task::none(),
                }
            }
            Message::TagSelectSorting(sorting) => match self.tag.controller.set_sorting(sorting) {
                Some(req) => self.reload_tag_items(req),
                None => Task::none(),
            },
            Message::TagSelectOrder(order) => match self.tag.controller.set_order(Some(order)) {
                Some(req) => self.reload_tag_items(req),
                None => Task::none(),
            },
            Message::TagSelectTopRange(range) => match self.tag.controller.set_top_range(range) {
                Some(req) => self.reload_tag_items(req),
                None => Task::none(),
            },
            Message::TagSearchThisTag => {
                let Some(query) = self.tag.controller.search_query_string() else {
                    return Task::none();
                };
                self.tag.cancel_in_flight_thumbnails();
                self.open_search_with_query(query)
            }
            Message::TagOpenDirectoryHandOff => {
                self.open_wallhaven_url(ProfileTagUnsupportedAction::tag_directory_url());
                Task::none()
            }
            Message::UploaderBack => {
                let target = self.nav_stack.pop().unwrap_or(Route::Home);
                self.restore_route(target)
            }
            Message::UploaderPageLoaded(response) => {
                let response = *response;
                let resp_gen = response.generation;
                let resp_scope = response.scope.clone();
                let resp_page = response.page;
                let previous = self.session.scope();
                let outcome = self
                    .uploader
                    .controller
                    .apply_response(&mut self.session, response);
                match outcome {
                    ApplyOutcome::Stale => Task::none(),
                    ApplyOutcome::Revoked(_) => self
                        .retire_changed_scope(&previous)
                        .unwrap_or_else(Task::none),
                    ApplyOutcome::Applied { .. } => {
                        self.record_provider_ok();
                        let scroll = if resp_page == 1 {
                            self.prune_gallery_after_page_one(GalleryKind::Uploader)
                        } else {
                            Task::none()
                        };
                        if self.uploader.page_in_flight.as_ref().is_some_and(|op| {
                            op.generation == resp_gen
                                && op.scope == resp_scope
                                && op.page == resp_page
                        }) {
                            self.uploader.page_in_flight = None;
                        }
                        if self.active_gallery_kind() == Some(GalleryKind::Uploader) {
                            Task::batch([
                                scroll,
                                self.sync_gallery_thumbnails(GalleryKind::Uploader),
                            ])
                        } else {
                            scroll
                        }
                    }
                    ApplyOutcome::Failed(err) => {
                        self.record_provider_error(&err);
                        if self.uploader.page_in_flight.as_ref().is_some_and(|op| {
                            op.generation == resp_gen
                                && op.scope == resp_scope
                                && op.page == resp_page
                        }) {
                            self.uploader.page_in_flight = None;
                        }
                        Task::none()
                    }
                }
            }
            Message::UploaderTogglePurity(purity) => {
                let next = toggle_purity_mask(self.uploader.controller.purity(), purity);
                match self.uploader.controller.set_purity(next) {
                    Some(req) => self.reload_uploader_items(req),
                    None => Task::none(),
                }
            }
            Message::UploaderSelectSorting(sorting) => {
                match self.uploader.controller.set_sorting(sorting) {
                    Some(req) => self.reload_uploader_items(req),
                    None => Task::none(),
                }
            }
            Message::UploaderSelectOrder(order) => {
                match self.uploader.controller.set_order(Some(order)) {
                    Some(req) => self.reload_uploader_items(req),
                    None => Task::none(),
                }
            }
            Message::UploaderSelectTopRange(range) => {
                match self.uploader.controller.set_top_range(range) {
                    Some(req) => self.reload_uploader_items(req),
                    None => Task::none(),
                }
            }
            Message::UploaderViewPublicCollections => {
                let Some(username) = self.uploader.controller.username().map(str::to_string) else {
                    return Task::none();
                };
                self.uploader.cancel_in_flight_thumbnails();
                self.nav_stack.clear();
                self.route = Route::Collections;
                self.collections_username_input = username.clone();
                self.collections_username_error = None;
                match self.collections.controller.load_user_collections(&username) {
                    Ok(req) => {
                        if self.collections.controller.selected_collection().is_none() {
                            self.collections.clear_items_work();
                        }
                        self.spawn_collection_list_request(req)
                    }
                    Err(err) => {
                        self.collections_username_error = Some(err.to_string());
                        Task::none()
                    }
                }
            }
            Message::UploaderSearchUploads => {
                let Some(query) = self.uploader.controller.search_query_string() else {
                    return Task::none();
                };
                self.uploader.cancel_in_flight_thumbnails();
                self.open_search_with_query(query)
            }
            Message::UploaderOpenProfileHandOff => {
                if let Some(username) = self.uploader.controller.username() {
                    match ProfileTagUnsupportedAction::user_profile_url(username) {
                        Ok(url) => self.open_wallhaven_url(&url),
                        Err(err) => {
                            self.session.set_notice(Some(SessionNotice::warning(err)));
                        }
                    }
                }
                Task::none()
            }
            Message::WindowOpened(id) => {
                self.window_id = Some(id);
                let mode = self.dwm_backdrop_mode();
                let snap_layout = self.snap_layout.clone();
                Task::batch([
                    iced::window::run(id, move |w| {
                        snap_layout.attach(w);
                        wallora_windows::apply_window_vibrancy(w, mode)
                    })
                    .map(Message::WindowVibrancyApplied),
                    iced::window::size(id).map(Message::WindowResized),
                    iced::window::scale_factor(id).map(Message::WindowScaleFactor),
                ])
            }
            Message::WindowClosed => {
                if self.tile_width_unsaved {
                    self.save_ui_prefs(self.ui_prefs.clone());
                }
                Task::none()
            }
            Message::WindowScaleFactor(factor) => {
                if factor.is_finite() && factor > 0.0 {
                    self.os_scale_factor = factor;
                }
                Task::none()
            }
            Message::WindowVibrancyApplied(ok) => {
                // Keep DWM acceptance independent from the renderer’s alpha probe.
                // The resolved material requires both, even when their events arrive out of order.
                self.vibrancy_active = ok;
                let _ = self.refresh_system_appearance();
                let appearance = self.glass_appearance();
                tracing::info!(
                    dwm_applied = ok,
                    surface_opaque = glass_shader::surface_alpha_opaque(),
                    vibrancy_active = appearance.dwm_active,
                    mode = ?appearance.mode,
                    "window vibrancy resolved"
                );
                Task::none()
            }
            Message::WindowCloseRequested => {
                // Flush a tile width whose debounced persist has not fired yet.
                if self.tile_width_unsaved {
                    self.save_ui_prefs(self.ui_prefs.clone());
                }
                self.window_id.map_or_else(Task::none, iced::window::close)
            }
            Message::WindowMinimizeRequested => self
                .window_id
                .map_or_else(Task::none, |id| iced::window::minimize(id, true)),
            Message::WindowToggleMaximizeRequested => {
                self.window_id.map_or_else(Task::none, |id| {
                    iced::window::toggle_maximize(id).chain(self.query_window_maximized())
                })
            }
            Message::WindowDragStart => self.window_id.map_or_else(Task::none, iced::window::drag),
            Message::WindowDragResize(dir) => self
                .window_id
                .filter(|_| !self.window_maximized)
                .map_or_else(Task::none, |id| iced::window::drag_resize(id, dir)),
            Message::TrafficLightsHover(hovered) => {
                self.traffic_lights_hovered = hovered;
                Task::none()
            }
            Message::WindowActivated(active) => {
                self.window_active = active;
                if active && self.refresh_system_appearance() {
                    // Windows flipped "Transparency effects" while the window was inactive.
                    let mode = self.dwm_backdrop_mode();
                    if mode == BackdropMode::Solid {
                        self.vibrancy_active = false;
                    }
                    if let Some(id) = self.window_id {
                        return iced::window::run(id, move |w| {
                            wallora_windows::apply_window_vibrancy(w, mode)
                        })
                        .map(Message::WindowVibrancyApplied);
                    }
                }
                Task::none()
            }
            Message::ToggleSidebar => self.toggle_sidebar_at(Instant::now()),
            Message::InspectorShortcut => {
                // The bare `I` key is ignored while an overlay owns the keyboard. Overlay buttons
                // (Spotlight's "Toggle Inspector") send `ToggleInspector` directly.
                if self.active_overlay.is_some() {
                    return Task::none();
                }
                self.update(Message::ToggleInspector)
            }
            Message::SetInspectorVisible(open) if open == self.ui_prefs.inspector_open => {
                Task::none()
            }
            Message::ToggleInspector | Message::SetInspectorVisible(_) => {
                // Routes without a gallery (Detail, Account, Settings) have no Inspector.
                if self.active_gallery_kind().is_none() {
                    return Task::none();
                }
                // Below the docking width the pane cannot show: say so instead of silently
                // flipping a saved preference the user cannot see.
                if !self.layout.can_dock_inspector() {
                    return self
                        .show_toast(HudLevel::Info, "Widen the window to show the Inspector");
                }
                let mut prefs = self.ui_prefs.clone();
                prefs.inspector_open = !prefs.inspector_open;
                self.save_ui_prefs(prefs);
                let size = Size::new(self.layout.window_width, self.layout.window_height);
                self.handle_window_resized(size)
            }
            Message::SetTileTargetWidth(width_px) => self.update_tile_width(width_px),
            Message::PersistTileTargetWidth(generation) => {
                if generation == self.tile_width_persist_gen && self.tile_width_unsaved {
                    self.save_ui_prefs(self.ui_prefs.clone());
                }
                Task::none()
            }
            Message::AdjustTileTargetWidth(delta) => {
                let next = (i32::from(self.ui_prefs.tile_target_width_px) + i32::from(delta)).clamp(
                    i32::from(MIN_TILE_TARGET_WIDTH_PX),
                    i32::from(MAX_TILE_TARGET_WIDTH_PX),
                ) as u16;
                self.update_tile_width(next)
            }
            Message::PageWheel(delta) => self.scroll_active_page_by_wheel(delta),
            Message::ScrollKick => Task::none(),
            Message::PageScrollKey(request) => {
                if self.active_overlay.is_some() {
                    return Task::none();
                }
                match self.page_scroll_target() {
                    Some(id) => glide_page(id, request),
                    None => Task::none(),
                }
            }
            Message::SetTileFitMode(cover) if cover == self.ui_prefs.tile_fit_cover => Task::none(),
            Message::SetTileFitMode(cover) => {
                let mut prefs = self.ui_prefs.clone();
                prefs.tile_fit_cover = cover;
                self.save_ui_prefs(prefs);
                Task::none()
            }
            Message::ToggleAlwaysShowMeta(enabled) => {
                let mut prefs = self.ui_prefs.clone();
                prefs.always_show_tile_meta = enabled;
                self.save_ui_prefs(prefs);
                Task::none()
            }
            Message::SetUiScalePercent(pct) => self.update_ui_scale(pct),
            Message::AdjustUiScalePercent(delta) => {
                let pct = self.ui_prefs.ui_scale_percent.saturating_add_signed(delta);
                let task = self.update_ui_scale(pct);
                let expiry = self.show_toast(
                    HudLevel::Info,
                    format!("Interface scale {}%", self.ui_prefs.ui_scale_percent),
                );
                Task::batch([task, expiry])
            }
            Message::ResetUiScale => {
                let task = self.update_ui_scale(wallora_core::domain::DEFAULT_UI_SCALE_PERCENT);
                let expiry = self.show_toast(HudLevel::Info, "Interface scale reset to 100%");
                Task::batch([task, expiry])
            }
            Message::SetBackdropMode(mode) => {
                let mut prefs = self.ui_prefs.clone();
                prefs.backdrop_mode = mode;
                self.save_ui_prefs(prefs);
                if mode == BackdropMode::Solid {
                    self.vibrancy_active = false;
                }
                let mode = self.dwm_backdrop_mode();
                if let Some(id) = self.window_id {
                    iced::window::run(id, move |w| wallora_windows::apply_window_vibrancy(w, mode))
                        .map(Message::WindowVibrancyApplied)
                } else {
                    Task::none()
                }
            }
            Message::ToggleReduceMotion(enabled) => {
                let mut prefs = self.ui_prefs.clone();
                prefs.reduce_motion = Some(enabled);
                self.save_ui_prefs(prefs);
                if self.effective_reduce_motion() {
                    self.sidebar_slide = None;
                }
                Task::none()
            }
            Message::ResetReduceMotionToSystem => {
                let mut prefs = self.ui_prefs.clone();
                prefs.reduce_motion = None;
                self.save_ui_prefs(prefs);
                if self.effective_reduce_motion() {
                    self.sidebar_slide = None;
                }
                Task::none()
            }
            Message::CopyDiagnosticPath(path) => {
                let expiry = self.show_toast(HudLevel::Info, format!("Copied path: {path}"));
                Task::batch([iced::clipboard::write(path), expiry])
            }
            Message::OpenSpotlight => {
                if self.active_overlay == Some(ActiveOverlay::Spotlight) {
                    self.dismiss_active_overlay()
                } else {
                    self.clear_overlay_and_draft();
                    self.active_overlay = Some(ActiveOverlay::Spotlight);
                    self.overlay_trigger_focus_id = Some(self.header_ids.spotlight_button.clone());
                    self.spotlight_query = self.search_query_input.clone();
                    operation::focus(self.spotlight_input_id.clone())
                }
            }
            Message::SpotlightQueryChanged(query) => {
                self.spotlight_query = query;
                Task::none()
            }
            Message::SpotlightInsertToken(token) => {
                if self.spotlight_query.trim().is_empty() {
                    self.spotlight_query = token.to_string();
                } else if !self.spotlight_query.ends_with(' ') {
                    self.spotlight_query.push(' ');
                    self.spotlight_query.push_str(token);
                } else {
                    self.spotlight_query.push_str(token);
                }
                operation::focus(self.spotlight_input_id.clone())
            }
            Message::SpotlightSubmit => {
                let query = self.spotlight_query.trim().to_string();
                self.clear_overlay_and_draft();
                if self.route == Route::Search {
                    // Refining the current search keeps its filters and navigation history, but a
                    // new query is no longer a "More like this" search.
                    self.similarity_context = None;
                    self.search_query_input = query.clone();
                    let req = self
                        .search
                        .controller
                        .set_terms(SearchTerms::raw(query))
                        .unwrap_or_else(|| self.search.controller.refresh());
                    return self.reload_gallery(GalleryKind::Search, req);
                }
                self.open_search_with_query(query)
            }
            Message::OpenShortcutHelp => {
                if self.active_overlay == Some(ActiveOverlay::ShortcutHelp) {
                    self.dismiss_active_overlay()
                } else {
                    self.clear_overlay_and_draft();
                    self.active_overlay = Some(ActiveOverlay::ShortcutHelp);
                    self.overlay_trigger_focus_id =
                        Some(self.header_ids.shortcut_help_button.clone());
                    operation::focus(self.shortcut_help_close_id.clone())
                }
            }
            Message::ToggleWallhavenHub => {
                if self.active_overlay == Some(ActiveOverlay::WallhavenHub) {
                    self.dismiss_active_overlay()
                } else {
                    self.clear_overlay_and_draft();
                    self.active_overlay = Some(ActiveOverlay::WallhavenHub);
                    self.overlay_trigger_focus_id =
                        Some(self.header_ids.wallhaven_hub_button.clone());
                    operation::focus(self.wallhaven_hub_close_id.clone())
                }
            }
            Message::DismissNotice => {
                self.session.set_notice(None);
                self.notice_hud = None;
                Task::none()
            }
            Message::DismissToast => {
                self.toast = None;
                Task::none()
            }
            Message::HudTimer(ticket) => self.handle_hud_timer(ticket),
            Message::HudHover(source, id, hovered) if self.hud_mounted() => {
                self.hud_hold_changed(source, id, |life, now| life.set_hover(hovered, now))
            }
            Message::HudFocus(source, id, focused) if self.hud_mounted() => {
                self.hud_hold_changed(source, id, |life, now| life.set_focus(focused, now))
            }
            Message::HudHover(..) | Message::HudFocus(..) => Task::none(),
            Message::HudFocusRecheck => {
                if self.hud_holds_focus() {
                    self.hud_focus_probe()
                } else {
                    Task::none()
                }
            }
            Message::AnimationTick(now) => {
                // Frames only smooth the picture; removal belongs to the HUD timers.
                self.hover_anim_now = now;
                self.toast_now = now;
                if self
                    .sidebar_slide
                    .is_some_and(|slide| !slide.is_active(now))
                {
                    self.sidebar_slide = None;
                }
                Task::none()
            }
            Message::SearchPresetResolution(val) => {
                if let Some(draft) = &mut self.search_filters_draft {
                    draft.atleast_input.clear();
                    draft.resolutions_input = toggle_comma_token(&draft.resolutions_input, &val);
                    draft.error = None;
                }
                Task::none()
            }
            Message::SearchPresetRatio(val) => {
                if let Some(draft) = &mut self.search_filters_draft {
                    draft.ratios_input = toggle_comma_token(&draft.ratios_input, &val);
                    draft.error = None;
                }
                Task::none()
            }
            Message::SearchPresetColor(hex) => {
                if let Some(draft) = &mut self.search_filters_draft {
                    let current = draft
                        .colors_input
                        .trim()
                        .trim_start_matches('#')
                        .to_ascii_lowercase();
                    let next = hex.trim().trim_start_matches('#').to_ascii_lowercase();
                    if current == next {
                        draft.colors_input.clear();
                    } else {
                        draft.colors_input = format!("#{next}");
                    }
                    draft.error = None;
                }
                Task::none()
            }
            Message::SearchRemoveAtleast => {
                self.search_atleast_input.clear();
                self.submit_search()
            }
            Message::SearchRemoveResolution(val) => {
                self.search_resolutions_input =
                    remove_comma_token(&self.search_resolutions_input, &val);
                self.submit_search()
            }
            Message::SearchRemoveRatio(val) => {
                self.search_ratios_input = remove_comma_token(&self.search_ratios_input, &val);
                self.submit_search()
            }
            Message::SearchRemoveColor => {
                self.search_colors_input.clear();
                self.submit_search()
            }
        }
    }

    fn spawn_wallpaper_fetch(
        &self,
        id: WallpaperId,
        op_id: u64,
        scope: SessionScope,
    ) -> (Task<Message>, Handle) {
        let client = Arc::clone(&self.client);
        let msg_scope = scope.clone();
        let msg_id = id.clone();
        let (task, handle) = Task::perform(
            async move { client.wallpaper(id, scope).await },
            move |result| Message::DetailMetadataLoaded {
                op_id,
                scope: msg_scope,
                id: msg_id,
                result: Box::new(result),
            },
        )
        .abortable();
        (task, handle)
    }

    fn open_detail(
        &mut self,
        id: WallpaperId,
        summary: Option<Wallpaper>,
        return_to: GalleryKind,
    ) -> Task<Message> {
        self.clear_detail();
        self.inspector_in_flight = None;
        self.detail_actual_pixels = false;
        let thumb_handle = match return_to {
            GalleryKind::Home => self.home.thumbnail_state(&id),
            GalleryKind::Search => self.search.thumbnail_state(&id),
            GalleryKind::Collections => self.collections.thumbnail_state(&id),
            GalleryKind::Tag => self.tag.thumbnail_state(&id),
            GalleryKind::Uploader => self.uploader.thumbnail_state(&id),
        };
        let warm_thumb = match thumb_handle {
            ThumbnailViewState::Loaded { handle, .. } => Some(handle.clone()),
            _ => None,
        };
        match return_to {
            GalleryKind::Home => self.home.cancel_in_flight_thumbnails(),
            GalleryKind::Search => self.search.cancel_in_flight_thumbnails(),
            GalleryKind::Collections => self.collections.cancel_in_flight_thumbnails(),
            GalleryKind::Tag => self.tag.cancel_in_flight_thumbnails(),
            GalleryKind::Uploader => self.uploader.cancel_in_flight_thumbnails(),
        }
        self.route = Route::Detail(id.clone());
        let op_id = self.allocate_op_id();
        let scope = self.session.scope();
        let (fetch_task, handle) = self.spawn_wallpaper_fetch(id.clone(), op_id, scope);
        self.detail = Some(DetailState {
            wallpaper_id: id.clone(),
            return_to,
            metadata: DetailMetadataState::Loading {
                summary,
                op_id,
                handle: handle.abort_on_drop(),
            },
            preview: DetailPreviewState::Idle,
            blurred_backdrop: None,
            blur_handle: None,
            download: DetailDownloadState::Idle,
            copy_feedback: None,
        });
        if !self.effective_reduce_motion()
            && let Some(thumb) = warm_thumb
        {
            let blur_task = self.spawn_blurred_backdrop_for_detail(thumb, id);
            Task::batch([fetch_task, blur_task])
        } else {
            fetch_task
        }
    }

    fn step_detail(&mut self, delta: isize) -> Task<Message> {
        let (return_to, active_id, busy_download) = match &self.detail {
            Some(detail) => (
                detail.return_to,
                detail.wallpaper_id.clone(),
                // Only the native Save dialog blocks stepping. A running download moves to the
                // background when the next wallpaper opens (see `clear_detail`).
                matches!(detail.download, DetailDownloadState::PickingLocation { .. }),
            ),
            None => return Task::none(),
        };
        if !matches!(self.route, Route::Detail(_)) || busy_download {
            return Task::none();
        }
        let items = self.gallery_items(return_to);
        let Some(pos) = items.iter().position(|w| w.id == active_id) else {
            return Task::none();
        };
        let Some(next_idx) = pos.checked_add_signed(delta) else {
            return Task::none();
        };
        let Some(next_wp) = items.get(next_idx).cloned() else {
            return Task::none();
        };
        self.set_gallery_selected(return_to, Some(next_idx));
        self.open_detail(next_wp.id.clone(), Some(next_wp), return_to)
    }

    fn spawn_blurred_backdrop_for_detail(
        &mut self,
        source_handle: iced_image::Handle,
        id: WallpaperId,
    ) -> Task<Message> {
        let op_id = self.allocate_op_id();
        let scope = self.session.scope();
        let msg_scope = scope.clone();
        let msg_id = id.clone();
        let (task, handle) = Task::perform(
            async move {
                tokio::task::spawn_blocking(move || build_blurred_backdrop(&source_handle))
                    .await
                    .ok()
                    .flatten()
            },
            |opt| opt,
        )
        .then(move |opt| match opt {
            Some(handle) => Task::done(Message::DetailBackdropBlurReady {
                op_id,
                scope: msg_scope.clone(),
                id: msg_id.clone(),
                handle,
            }),
            None => Task::none(),
        })
        .abortable();

        if let Some(detail) = &mut self.detail {
            if let Some(old) = detail.blur_handle.take() {
                old.abort();
            }
            detail.blur_handle = Some(handle.abort_on_drop());
        }
        task
    }

    fn cache_inspector_wallpaper(&mut self, wallpaper: Wallpaper) {
        // Full metadata arrived (from the Inspector or from Detail): any earlier Inspector
        // failure for this wallpaper is resolved.
        if self
            .inspector_error
            .as_ref()
            .is_some_and(|(failed, _)| *failed == wallpaper.id)
        {
            self.inspector_error = None;
        }
        if self.inspector_cache.len() >= 64 && !self.inspector_cache.contains_key(&wallpaper.id) {
            self.inspector_cache.clear();
        }
        self.inspector_cache.insert(wallpaper.id.clone(), wallpaper);
    }

    fn inspector_visible(&self, kind: GalleryKind) -> bool {
        self.layout.inspector_docked && self.active_gallery_kind() == Some(kind)
    }

    fn maybe_spawn_inspector_fetch(&mut self, kind: GalleryKind) -> Task<Message> {
        if !self.inspector_visible(kind) {
            return Task::none();
        }
        let Some(idx) = self.gallery_selected(kind) else {
            return Task::none();
        };
        let Some(id) = self.gallery_items(kind).get(idx).map(|w| w.id.clone()) else {
            return Task::none();
        };
        if self.inspector_cache.contains_key(&id) {
            return Task::none();
        }
        // A failed fetch waits for an explicit Retry instead of looping on every reselect.
        if self
            .inspector_error
            .as_ref()
            .is_some_and(|(failed, _)| *failed == id)
        {
            return Task::none();
        }
        let scope = self.session.scope();
        if self
            .inspector_in_flight
            .as_ref()
            .is_some_and(|(active_id, op)| *active_id == id && op.scope == scope)
        {
            return Task::none();
        }
        if let Some((_, old)) = self.inspector_in_flight.take() {
            old.handle.abort();
        }
        let op_id = self.allocate_op_id();
        let client = Arc::clone(&self.client);
        let msg_scope = scope.clone();
        let msg_id = id.clone();
        let fetch_id = id.clone();
        let (task, handle) = Task::perform(
            async move { client.wallpaper(fetch_id, scope).await },
            move |result| Message::InspectorMetadataLoaded {
                op_id,
                scope: msg_scope,
                id: msg_id,
                result: Box::new(result),
            },
        )
        .abortable();
        self.inspector_in_flight = Some((
            id,
            InFlight {
                id: op_id,
                scope: self.session.scope(),
                handle: handle.abort_on_drop(),
            },
        ));
        task
    }

    fn save_ui_prefs(&mut self, next: UiPreferences) {
        // Every save writes the whole preference set, including any live tile width.
        self.tile_width_unsaved = false;
        let sanitized = next.sanitized();
        match self.session.update_ui_preferences(sanitized.clone()) {
            Ok(saved) => self.ui_prefs = saved,
            Err(err) => {
                tracing::warn!(reason = %err, "failed to persist UI preferences");
                self.ui_prefs = sanitized;
            }
        }
    }

    fn update_ui_scale(&mut self, percent: u16) -> Task<Message> {
        let percent = percent.clamp(MIN_UI_SCALE_PERCENT, MAX_UI_SCALE_PERCENT);
        if percent == self.ui_prefs.ui_scale_percent {
            return Task::none();
        }
        let previous_scale = self.scale_factor();
        let mut prefs = self.ui_prefs.clone();
        prefs.ui_scale_percent = percent;
        self.save_ui_prefs(prefs);
        // The OS client area stays the same. Iced divides it by the new app scale.
        let ratio = previous_scale / self.scale_factor();
        let reflow = self.handle_window_resized(Size::new(
            self.layout.window_width * ratio,
            self.layout.window_height * ratio,
        ));
        if let Some(id) = self.window_id {
            // Confirm the viewport after Iced synchronizes the new scale. A native
            // resize and the scale message can arrive in the same event batch.
            Task::batch([reflow, iced::window::size(id).map(Message::WindowResized)])
        } else {
            reflow
        }
    }

    /// The scrollable that carries the active route's page, if the route has one.
    fn page_scroll_target(&self) -> Option<Id> {
        match &self.route {
            Route::Detail(_) => Some(Id::new(views::detail::METADATA_SCROLL_ID)),
            Route::Settings => Some(Id::new(views::settings::SCROLL_ID)),
            Route::Account => Some(Id::new(views::account::SCROLL_ID)),
            _ => self
                .active_gallery_kind()
                .map(|kind| self.gallery_scrollable_id(kind).clone()),
        }
    }

    /// Scrolls the active page by a wheel notch that no widget consumed. Uses the same distance as
    /// Iced's own scrollable (60 px per line) so both paths feel identical.
    fn scroll_active_page_by_wheel(&mut self, delta: iced::mouse::ScrollDelta) -> Task<Message> {
        let (dy, eased) = match delta {
            iced::mouse::ScrollDelta::Lines { y, .. } => (-y * 60.0, true),
            iced::mouse::ScrollDelta::Pixels { y, .. } => (-y, false),
        };
        if dy.abs() <= f32::EPSILON {
            return Task::none();
        }
        match self.page_scroll_target() {
            // A mouse notch eases like a notch over the page itself; touchpad pixels pass
            // straight through.
            Some(id) if eased => glide_page(id, ScrollRequest::By(dy)),
            Some(id) => operation::scroll_by(id, AbsoluteOffset { x: 0.0, y: dy }),
            None => Task::none(),
        }
    }

    fn update_tile_width(&mut self, width_px: u16) -> Task<Message> {
        let width = width_px.clamp(MIN_TILE_TARGET_WIDTH_PX, MAX_TILE_TARGET_WIDTH_PX);
        // Slider drags and zooming at a limit repeat the same value: skip the reflow entirely.
        if width == self.ui_prefs.tile_target_width_px {
            return Task::none();
        }
        // Apply live, but persist once the value settles instead of on every slider event.
        self.ui_prefs.tile_target_width_px = width;
        self.tile_width_unsaved = true;
        self.tile_width_persist_gen = self.tile_width_persist_gen.wrapping_add(1);
        let generation = self.tile_width_persist_gen;
        let size = Size::new(self.layout.window_width, self.layout.window_height);
        let reflow = self.handle_window_resized(size);
        let persist = Task::perform(
            async move { tokio::time::sleep(TILE_WIDTH_PERSIST_DELAY).await },
            move |()| Message::PersistTileTargetWidth(generation),
        );
        Task::batch([reflow, persist])
    }

    fn open_search_with_color(&mut self, hex: String) -> Task<Message> {
        self.clear_overlay_and_draft();
        self.nav_stack.clear();
        self.clear_detail();
        self.similarity_context = None;
        self.route = Route::Search;
        let normalized = hex.trim().trim_start_matches('#').to_ascii_lowercase();
        let defaults = self.session.browse_defaults();
        let mut filters = DiscoveryFilters::from_defaults(&defaults);
        self.search_query_input.clear();
        self.search_atleast_input.clear();
        self.search_resolutions_input = format_resolutions(&defaults.resolutions);
        self.search_ratios_input = format_ratios(&defaults.aspect_ratios);
        if let Ok(parsed) = parse_color_input(&normalized) {
            filters.colors = parsed.clone();
            self.search_colors_input = parsed.map_or_else(String::new, |c| format!("#{c}"));
        } else {
            self.search_colors_input.clear();
        }
        self.search_filter_error = None;
        let terms_req = self.search.controller.set_terms(SearchTerms::default());
        let filters_req = self.search.controller.set_filters(filters);
        let req = filters_req
            .or(terms_req)
            .unwrap_or_else(|| self.search.controller.refresh());
        self.reload_gallery(GalleryKind::Search, req)
    }

    fn start_detail_or_inspector_save_dialog(&mut self) -> Task<Message> {
        if !matches!(self.route, Route::Detail(_)) {
            let Some(kind) = self.active_gallery_kind() else {
                return Task::none();
            };
            let Some(idx) = self.gallery_selected(kind) else {
                return Task::none();
            };
            let Some(summary) = self.gallery_items(kind).get(idx).cloned() else {
                return Task::none();
            };
            if let Some(existing) = &self.detail {
                let busy = matches!(
                    existing.download,
                    DetailDownloadState::PickingLocation { .. }
                        | DetailDownloadState::Downloading { .. }
                );
                if busy && existing.wallpaper_id == summary.id {
                    return Task::none();
                }
                if matches!(
                    existing.download,
                    DetailDownloadState::PickingLocation { .. }
                ) {
                    return self
                        .show_toast(HudLevel::Info, "Finish choosing the save location first");
                }
                // A finished or running save of another wallpaper: a running one carries on in
                // the background, a finished one is dropped.
                self.clear_detail();
            }
            if self.is_saving_in_background(&summary.id) {
                return Task::none();
            }
            let wallpaper = self
                .inspector_cache
                .get(&summary.id)
                .cloned()
                .unwrap_or(summary);
            if wallpaper.path.is_empty() {
                return Task::none();
            }
            self.detail = Some(DetailState {
                wallpaper_id: wallpaper.id.clone(),
                return_to: kind,
                metadata: DetailMetadataState::Loaded(Box::new(wallpaper)),
                preview: DetailPreviewState::Idle,
                blurred_backdrop: None,
                blur_handle: None,
                download: DetailDownloadState::Idle,
                copy_feedback: None,
            });
        }
        self.start_detail_save_dialog()
    }

    fn open_tag_route(&mut self, tag_id: u64, hint_name: Option<String>) -> Task<Message> {
        let reqs = match self.tag.controller.open_tag(tag_id, hint_name) {
            Ok(reqs) => reqs,
            Err(err) => {
                self.session.set_notice(Some(SessionNotice::warning(err)));
                return Task::none();
            }
        };
        let previous = self.route.clone();
        self.push_nav_stack(previous.clone());
        self.cancel_active_route_view_work(&previous);
        self.route = Route::Tag(tag_id);
        self.reload_tag_all(reqs)
    }

    fn open_uploader_route(&mut self, raw_username: &str) -> Task<Message> {
        let clean = match validate_username(raw_username) {
            Ok(clean) => clean,
            Err(err) => {
                self.session.set_notice(Some(SessionNotice::warning(err)));
                return Task::none();
            }
        };
        let req = match self.uploader.controller.open_uploader(&clean) {
            Ok(req) => req,
            Err(err) => {
                self.session.set_notice(Some(SessionNotice::warning(err)));
                return Task::none();
            }
        };
        let previous = self.route.clone();
        self.push_nav_stack(previous.clone());
        self.cancel_active_route_view_work(&previous);
        self.route = Route::Uploader(clean);
        self.reload_uploader_items(req)
    }

    fn restore_gallery_view(&mut self, kind: GalleryKind) -> Task<Message> {
        self.sync_selection_by_id(kind);
        let items_empty = self.gallery_items(kind).is_empty();
        let is_failed = self.gallery_is_failed(kind);
        let scroll_y = self.gallery_metrics(kind).scroll_y;
        let focus_target = if !items_empty {
            self.gallery_focus_id(kind).clone()
        } else if is_failed {
            self.gallery_retry_focus_id(kind).clone()
        } else {
            match kind {
                GalleryKind::Search => self.search_input_ids.query.clone(),
                GalleryKind::Collections => self.collections_username_input_id.clone(),
                _ => self.gallery_focus_id(kind).clone(),
            }
        };
        let focus_task = operation::focus(focus_target);
        let scroll_and_focus = if scroll_y > 0.0 {
            let scroll_task = operation::scroll_to(
                self.gallery_scrollable_id(kind).clone(),
                AbsoluteOffset {
                    x: Some(0.0),
                    y: Some(scroll_y),
                },
            );
            Task::chain(scroll_task, focus_task)
        } else {
            focus_task
        };
        let thumb_task = self.sync_gallery_thumbnails(kind);
        if thumb_task.units() == 0 {
            scroll_and_focus
        } else {
            Task::batch([scroll_and_focus, thumb_task])
        }
    }

    fn restore_route(&mut self, target: Route) -> Task<Message> {
        let previous = self.route.clone();
        self.cancel_active_route_view_work(&previous);
        match target {
            Route::Home => {
                self.route = Route::Home;
                self.restore_gallery_view(GalleryKind::Home)
            }
            Route::Search => {
                self.route = Route::Search;
                self.restore_gallery_view(GalleryKind::Search)
            }
            Route::Collections => {
                self.route = Route::Collections;
                self.restore_gallery_view(GalleryKind::Collections)
            }
            Route::Tag(id) => {
                self.route = Route::Tag(id);
                let already_loaded = self.tag.controller.tag_id() == Some(id)
                    && (*self.tag.controller.items_status() != DiscoveryStatus::Idle
                        || self.tag.controller.is_loading_items()
                        || *self.tag.controller.metadata_status() != TagMetadataStatus::Idle
                        || self.tag.controller.is_loading_metadata());
                if already_loaded {
                    self.restore_gallery_view(GalleryKind::Tag)
                } else {
                    self.ensure_route_loaded(Route::Tag(id))
                }
            }
            Route::Uploader(username) => {
                self.route = Route::Uploader(username.clone());
                let already_loaded = self.uploader.controller.username() == Some(username.as_str())
                    && (*self.uploader.controller.status() != DiscoveryStatus::Idle
                        || self.uploader.controller.is_loading());
                if already_loaded {
                    self.restore_gallery_view(GalleryKind::Uploader)
                } else {
                    self.ensure_route_loaded(Route::Uploader(username))
                }
            }
            Route::Detail(id) => {
                let return_to = match self.nav_stack.last() {
                    Some(Route::Search) => GalleryKind::Search,
                    Some(Route::Collections) => GalleryKind::Collections,
                    Some(Route::Tag(_)) => GalleryKind::Tag,
                    Some(Route::Uploader(_)) => GalleryKind::Uploader,
                    _ => GalleryKind::Home,
                };
                let summary = self
                    .gallery_items(return_to)
                    .iter()
                    .find(|w| w.id == id)
                    .cloned();
                self.open_detail(id, summary, return_to)
            }
            Route::Account => {
                self.route = Route::Account;
                Task::none()
            }
            Route::Settings => {
                self.route = Route::Settings;
                self.request_cache_stats()
            }
        }
    }

    fn detail_back(&mut self) -> Task<Message> {
        let fallback = match self
            .detail
            .as_ref()
            .map_or(GalleryKind::Home, |d| d.return_to)
        {
            GalleryKind::Home => Route::Home,
            GalleryKind::Search => Route::Search,
            GalleryKind::Collections => Route::Collections,
            GalleryKind::Tag => self.tag.controller.tag_id().map_or(Route::Home, Route::Tag),
            GalleryKind::Uploader => self
                .uploader
                .controller
                .username()
                .map_or(Route::Home, |u| Route::Uploader(u.to_string())),
        };
        let target = self.nav_stack.pop().unwrap_or(fallback);
        self.restore_route(target)
    }

    fn retry_detail_metadata(&mut self) -> Task<Message> {
        let Some(detail) = &self.detail else {
            return Task::none();
        };
        let summary = detail.wallpaper().cloned();
        let id = detail.wallpaper_id.clone();
        let op_id = self.allocate_op_id();
        let scope = self.session.scope();
        let (task, handle) = self.spawn_wallpaper_fetch(id, op_id, scope);
        if let Some(detail) = &mut self.detail {
            if let DetailMetadataState::Loading { handle: old, .. } = &detail.metadata {
                old.abort();
            }
            detail.metadata = DetailMetadataState::Loading {
                summary,
                op_id,
                handle: handle.abort_on_drop(),
            };
        }
        task
    }

    fn spawn_detail_preview(&mut self, force_fallback: bool) -> Task<Message> {
        let Some(detail) = &self.detail else {
            return Task::none();
        };
        let Some(wallpaper) = detail.wallpaper().cloned() else {
            return Task::none();
        };
        let fallback_used = force_fallback || preview_exceeds_budget(&wallpaper);
        let raw_url = if fallback_used {
            select_fallback_preview_url(&wallpaper.thumbs)
        } else if !wallpaper.path.is_empty() {
            wallpaper.path.as_str()
        } else {
            select_fallback_preview_url(&wallpaper.thumbs)
        };
        let scope = self.session.scope();
        let request = match ImageRequest::preview_url(raw_url, scope.clone()) {
            Ok(req) => req,
            Err(err) => {
                if let Some(detail) = &mut self.detail {
                    detail.cancel_preview();
                    detail.preview = DetailPreviewState::Failed {
                        message: thumbnail_error_message(&err),
                    };
                }
                return Task::none();
            }
        };

        let op_id = self.allocate_op_id();
        let cancel = CancelToken::new();
        let cancel_for_task = cancel.clone();
        let loader = self.thumbnail_loader.clone();
        let id = wallpaper.id.clone();
        let msg_scope = scope.clone();

        let (task, handle) = Task::perform(
            async move { loader.load(request, cancel_for_task).await },
            move |result| Message::DetailPreviewLoaded {
                op_id,
                scope: msg_scope,
                id,
                fallback_used,
                result,
            },
        )
        .abortable();

        if let Some(detail) = &mut self.detail {
            detail.cancel_preview();
            detail.preview = DetailPreviewState::Loading {
                op_id,
                scope,
                fallback_used,
                cancel,
                handle: handle.abort_on_drop(),
            };
        }
        task
    }

    fn open_search_with_query(&mut self, query: String) -> Task<Message> {
        self.clear_overlay_and_draft();
        self.nav_stack.clear();
        self.clear_detail();
        self.similarity_context = None;
        self.route = Route::Search;
        let defaults = self.session.browse_defaults();
        let default_filters = DiscoveryFilters::from_defaults(&defaults);
        self.search_query_input = query.clone();
        self.search_atleast_input.clear();
        self.search_resolutions_input = format_resolutions(&defaults.resolutions);
        self.search_ratios_input = format_ratios(&defaults.aspect_ratios);
        self.search_colors_input.clear();
        self.search_filter_error = None;

        let terms_req = self.search.controller.set_terms(SearchTerms::raw(query));
        let filters_req = self.search.controller.set_filters(default_filters);
        let req = filters_req
            .or(terms_req)
            .unwrap_or_else(|| self.search.controller.refresh());
        self.reload_gallery(GalleryKind::Search, req)
    }

    fn start_detail_save_dialog(&mut self) -> Task<Message> {
        let Some(detail) = &self.detail else {
            return Task::none();
        };
        if matches!(
            detail.download,
            DetailDownloadState::PickingLocation { .. } | DetailDownloadState::Downloading { .. }
        ) {
            return Task::none();
        }
        if self.is_saving_in_background(&detail.wallpaper_id) {
            return self.show_toast(HudLevel::Info, "This wallpaper is already being saved");
        }
        let Some(wallpaper) = detail.full_wallpaper() else {
            return Task::none();
        };
        let default_name = default_download_filename(wallpaper);
        let id = detail.wallpaper_id.clone();
        self.inspector_save_results
            .retain(|(saved, _)| *saved != id);
        let op_id = self.allocate_op_id();
        let scope = self.session.scope();
        let msg_scope = scope.clone();

        let (task, handle) = pick_download_destination(default_name, self.window_id)
            .map(move |path| Message::DetailSavePathPicked {
                op_id,
                scope: msg_scope.clone(),
                id: id.clone(),
                path,
            })
            .abortable();

        if let Some(detail) = &mut self.detail {
            detail.download = DetailDownloadState::PickingLocation {
                op_id,
                scope,
                handle: handle.abort_on_drop(),
            };
        }
        task
    }

    fn start_detail_download(
        &mut self,
        op_id: u64,
        scope: SessionScope,
        id: WallpaperId,
        path: Option<PathBuf>,
    ) -> Task<Message> {
        if scope != self.session.scope() {
            return Task::none();
        }
        let matches_picking = self.detail.as_ref().is_some_and(|d| {
            d.wallpaper_id == id
                && matches!(
                    &d.download,
                    DetailDownloadState::PickingLocation {
                        op_id: active_op,
                        scope: active_scope,
                        ..
                    } if *active_op == op_id && *active_scope == scope
                )
        });
        if !matches_picking {
            return Task::none();
        }

        let Some(destination) = path else {
            if let Some(detail) = &mut self.detail {
                detail.download = DetailDownloadState::Idle;
            }
            if !matches!(self.route, Route::Detail(_)) {
                // Cancelled from the Inspector: nothing to show, so drop the headless state.
                self.clear_detail();
            }
            return if matches!(self.route, Route::Detail(_)) {
                operation::focus(self.detail_save_focus_id.clone())
            } else {
                Task::none()
            };
        };

        let request = {
            let Some(detail) = &self.detail else {
                return Task::none();
            };
            let Some(wallpaper) = detail.full_wallpaper().or_else(|| detail.wallpaper()) else {
                return Task::none();
            };
            match DownloadRequest::for_wallpaper(wallpaper, destination.clone()) {
                Ok(req) => req,
                Err(err) => return self.finish_save(id, None, Err(err)),
            }
        };

        let dl_op_id = self.allocate_op_id();
        let total_bytes = request.expected_file_size;
        let cancel = CancelToken::new();
        let cancel_for_task = cancel.clone();
        let downloader = OriginalDownloader::new(
            Arc::clone(&self.client),
            self.image_guard.clone(),
            Arc::clone(&self.file_publisher),
        );
        let msg_scope = scope.clone();
        let msg_id = id.clone();

        let (task, handle) = Task::stream(iced::stream::channel(
            16,
            move |mut output: iced::futures::channel::mpsc::Sender<Message>| async move {
                let (prog_tx, mut prog_rx) = tokio::sync::mpsc::unbounded_channel();
                let download_fut =
                    downloader.download_with_progress(request, cancel_for_task, Some(prog_tx));
                tokio::pin!(download_fut);

                let result = loop {
                    tokio::select! {
                        res = &mut download_fut => break res,
                        Some(prog) = prog_rx.recv() => {
                            let _ = output.try_send(Message::DetailDownloadProgress {
                                op_id: dl_op_id,
                                scope: msg_scope.clone(),
                                id: msg_id.clone(),
                                bytes_written: prog.bytes_written,
                                total_bytes: prog.total_bytes,
                            });
                        }
                    }
                };

                let _ = output
                    .send(Message::DetailDownloadFinished {
                        op_id: dl_op_id,
                        scope: msg_scope,
                        id: msg_id,
                        result,
                    })
                    .await;
            },
        ))
        .abortable();

        if let Some(detail) = &mut self.detail {
            detail.download = DetailDownloadState::Downloading {
                op_id: dl_op_id,
                scope,
                target: destination,
                bytes_written: 0,
                total_bytes,
                cancel,
                handle: handle.abort_on_drop(),
            };
        }
        task
    }

    /// Only called for a validated picker/worker result. A detached completion must never
    /// clear a different wallpaper's foreground save or move the user's focus.
    fn finish_save(
        &mut self,
        id: WallpaperId,
        background_target: Option<PathBuf>,
        result: Result<DownloadOutcome, DownloadError>,
    ) -> Task<Message> {
        let (download, expiry) = match result {
            Ok(outcome) => {
                let expiry =
                    self.show_toast(HudLevel::Info, format!("Saved {}", outcome.path.display()));
                (
                    DetailDownloadState::Saved {
                        path: outcome.path,
                        bytes_written: outcome.bytes_written,
                        collision_renamed: outcome.collision_renamed,
                    },
                    expiry,
                )
            }
            Err(DownloadError::Cancelled { .. }) => (DetailDownloadState::Idle, Task::none()),
            Err(err) => {
                let message = err.user_message();
                let part_path = err.part_path().map(PathBuf::from);
                let toast = if let Some(target) = &background_target {
                    let mut toast = format!("Couldn't save {}: {message}", target.display());
                    if let Some(part) = &part_path {
                        toast.push_str(&format!(" (partial file kept at {})", part.display()));
                    }
                    toast
                } else {
                    message.clone()
                };
                (
                    DetailDownloadState::Failed { message, part_path },
                    self.show_toast(HudLevel::Error, toast),
                )
            }
        };

        if background_target.is_none()
            && let Some(detail) = &mut self.detail
        {
            if matches!(self.route, Route::Detail(_)) {
                detail.download = download;
                return Task::batch([operation::focus(self.detail_save_focus_id.clone()), expiry]);
            }
            // Drop the Inspector's headless Detail without detaching a finished worker.
            detail.download = DetailDownloadState::Idle;
            self.clear_detail();
        }
        if !matches!(download, DetailDownloadState::Idle) {
            self.inspector_save_results.insert(0, (id, download));
            self.inspector_save_results
                .truncate(MAX_INSPECTOR_SAVE_RESULTS);
        }
        expiry
    }

    fn cancel_detail_download(&mut self) {
        let Some(detail) = &mut self.detail else {
            return;
        };
        if let DetailDownloadState::Downloading { cancel, handle, .. } = &detail.download {
            cancel.cancel();
            handle.abort();
            detail.download = DetailDownloadState::Idle;
        }
    }

    fn open_wallhaven_url(&mut self, url: &str) {
        if let Err(err) = (self.launch_browser)(url) {
            self.session.set_notice(Some(SessionNotice::warning(format!(
                "Could not open wallhaven.cc in browser: {err}"
            ))));
        }
    }

    fn query_window_maximized(&self) -> Task<Message> {
        self.window_id.map_or_else(Task::none, |id| {
            iced::window::is_maximized(id)
                .map(move |maximized| Message::WindowMaximizedChanged { id, maximized })
        })
    }

    fn toggle_sidebar_at(&mut self, now: Instant) -> Task<Message> {
        let was_visible = self.layout.sidebar_visible;
        self.sidebar_collapsed = !self.sidebar_collapsed;
        let size = Size::new(self.layout.window_width, self.layout.window_height);
        let task = self.handle_window_resized(size);
        let visible = self.layout.sidebar_visible;
        if was_visible != visible && !self.effective_reduce_motion() {
            let mut slide = self
                .sidebar_slide
                .unwrap_or_else(|| motion::Transition::at(f32::from(u8::from(was_visible)), now));
            let (duration, curve) = if visible {
                (motion::MEDIUM, motion::Curve::Out)
            } else {
                (motion::exit_of(motion::MEDIUM), motion::Curve::In)
            };
            slide.retarget(f32::from(u8::from(visible)), now, duration, curve);
            self.sidebar_slide = Some(slide);
            self.hover_anim_now = now;
        }
        task
    }

    fn handle_window_resized(&mut self, size: Size) -> Task<Message> {
        // Minimising reports a degenerate size; keep the real layout until the window returns.
        if size.width < 1.0 || size.height < 1.0 {
            return Task::none();
        }
        let was_docked = self.layout.inspector_docked;
        self.apply_layout_metrics(size);
        if !self.layout.inspector_docked {
            self.inspector_in_flight = None;
        }
        let mut tasks = Vec::new();
        if let Some(kind) = self.active_gallery_kind() {
            tasks.push(self.clamp_gallery_scroll(kind));
            tasks.push(self.sync_gallery_thumbnails(kind));
            if !was_docked && self.inspector_visible(kind) {
                tasks.push(self.maybe_spawn_inspector_fetch(kind));
            }
        }
        Task::batch(tasks)
    }

    fn apply_gallery_key(&mut self, kind: GalleryKind, key: GridKey) -> Task<Message> {
        if key == GridKey::RetryThumbnail {
            let Some(id) = self
                .gallery_selected(kind)
                .and_then(|idx| self.gallery_items(kind).get(idx))
                .map(|w| w.id.clone())
            else {
                return Task::none();
            };
            // RetryThumbnail itself ignores tiles whose thumbnail has not failed.
            return self.update(Message::RetryThumbnail { kind, id });
        }
        if key == GridKey::Activate {
            if let Some(idx) = self.gallery_selected(kind)
                && let Some(wallpaper) = self.gallery_items(kind).get(idx).cloned()
            {
                let current = self.route.clone();
                self.push_nav_stack(current);
                return self.open_detail(wallpaper.id.clone(), Some(wallpaper), kind);
            }
            return Task::none();
        }
        let len = self.gallery_items(kind).len();
        let next = self
            .gallery_metrics(kind)
            .move_selection(self.gallery_selected(kind), len, key);
        let Some(idx) = next else {
            return Task::none();
        };
        let prev = self.gallery_selected(kind);
        self.set_gallery_selected(kind, Some(idx));
        if prev == Some(idx) {
            return Task::none();
        }

        let mut tasks = Vec::new();
        if let Some(target_y) = self.gallery_metrics(kind).scroll_target_for(idx) {
            self.gallery_metrics_mut(kind).scroll_y = target_y;
            tasks.push(operation::scroll_to(
                self.gallery_scrollable_id(kind).clone(),
                AbsoluteOffset {
                    x: Some(0.0),
                    y: Some(target_y),
                },
            ));
        }

        let thumb_task = self.sync_gallery_thumbnails(kind);
        if thumb_task.units() > 0 {
            tasks.push(thumb_task);
        }

        let near_bottom = self.gallery_metrics(kind).is_near_bottom(len, None);
        if near_bottom && let Some(next_task) = self.spawn_next_gallery_page(kind) {
            tasks.push(next_task);
        }

        let insp_task = self.maybe_spawn_inspector_fetch(kind);
        if insp_task.units() > 0 {
            tasks.push(insp_task);
        }

        Task::batch(tasks)
    }

    fn apply_search_filters(&mut self, filters: DiscoveryFilters) -> Task<Message> {
        self.similarity_context = None;
        match self.search.controller.set_filters(filters) {
            Some(req) => self.reload_gallery(GalleryKind::Search, req),
            None => Task::none(),
        }
    }

    fn parse_search_filter_inputs_from(
        base: &DiscoveryFilters,
        atleast_input: &str,
        resolutions_input: &str,
        ratios_input: &str,
        colors_input: &str,
    ) -> Result<DiscoveryFilters, String> {
        let atleast = parse_atleast_input(atleast_input)?;
        let resolutions = parse_resolutions_input(resolutions_input)?;
        let ratios = parse_ratios_input(ratios_input)?;
        let colors = parse_color_input(colors_input)?;
        Ok(DiscoveryFilters {
            atleast,
            resolutions,
            ratios,
            colors,
            ..base.clone()
        })
    }

    fn apply_search_filters_draft(&mut self) -> Task<Message> {
        let Some(draft) = self.search_filters_draft.as_ref() else {
            return self.submit_search();
        };
        let next_filters = match Self::parse_search_filter_inputs_from(
            &draft.filters,
            &draft.atleast_input,
            &draft.resolutions_input,
            &draft.ratios_input,
            &draft.colors_input,
        ) {
            Ok(filters) => filters,
            Err(err) => {
                if let Some(draft_mut) = &mut self.search_filters_draft {
                    draft_mut.error = Some(err);
                }
                return Task::none();
            }
        };

        let draft = self
            .search_filters_draft
            .take()
            .expect("draft checked above");
        self.search_atleast_input = draft.atleast_input;
        self.search_resolutions_input = draft.resolutions_input;
        self.search_ratios_input = draft.ratios_input;
        self.search_colors_input = draft.colors_input;
        self.search_filter_error = None;
        let dismiss_task = self.dismiss_active_overlay();

        let terms = SearchTerms::raw(self.search_query_input.clone());
        self.similarity_context = None;
        let terms_req = self.search.controller.set_terms(terms);
        let filters_req = self.search.controller.set_filters(next_filters);
        let req = filters_req.or(terms_req).or_else(|| {
            matches!(
                self.search.controller.status(),
                DiscoveryStatus::Idle | DiscoveryStatus::Failed { .. }
            )
            .then(|| self.search.controller.refresh())
        });
        let search_task = match req {
            Some(req) => self.reload_gallery(GalleryKind::Search, req),
            None => Task::none(),
        };
        if search_task.units() == 0 {
            dismiss_task
        } else if dismiss_task.units() == 0 {
            search_task
        } else {
            Task::batch([search_task, dismiss_task])
        }
    }

    fn submit_search(&mut self) -> Task<Message> {
        let base = self.search.controller.filters().clone();
        self.submit_search_with_filters(&base)
    }

    fn submit_search_with_filters(&mut self, base: &DiscoveryFilters) -> Task<Message> {
        let next_filters = match Self::parse_search_filter_inputs_from(
            base,
            &self.search_atleast_input,
            &self.search_resolutions_input,
            &self.search_ratios_input,
            &self.search_colors_input,
        ) {
            Ok(filters) => {
                self.search_filter_error = None;
                filters
            }
            Err(err) => {
                self.search_filter_error = Some(err);
                return Task::none();
            }
        };

        let terms = SearchTerms::raw(self.search_query_input.clone());
        self.similarity_context = None;
        let terms_req = self.search.controller.set_terms(terms);
        let filters_req = self.search.controller.set_filters(next_filters);
        let req = filters_req.or(terms_req).or_else(|| {
            matches!(
                self.search.controller.status(),
                DiscoveryStatus::Idle | DiscoveryStatus::Failed { .. }
            )
            .then(|| self.search.controller.refresh())
        });
        match req {
            Some(req) => self.reload_gallery(GalleryKind::Search, req),
            None => Task::none(),
        }
    }

    /// Resets only the filters to the session defaults. The typed query and the committed terms
    /// stay, so "No wallpapers match" followed by "Clear filters" never discards the search.
    fn clear_search_filters(&mut self) -> Task<Message> {
        self.clear_overlay_and_draft();
        self.similarity_context = None;
        let defaults = self.session.browse_defaults();
        self.search_atleast_input.clear();
        self.search_resolutions_input = format_resolutions(&defaults.resolutions);
        self.search_ratios_input = format_ratios(&defaults.aspect_ratios);
        self.search_colors_input.clear();
        self.search_filter_error = None;
        match self
            .search
            .controller
            .set_filters(DiscoveryFilters::from_defaults(&defaults))
        {
            Some(req) => self.reload_gallery(GalleryKind::Search, req),
            None => Task::none(),
        }
    }

    fn clear_search(&mut self) -> Task<Message> {
        self.clear_overlay_and_draft();
        self.similarity_context = None;
        let defaults = self.session.browse_defaults();
        self.sync_search_inputs_to_defaults(&defaults);
        let terms_req = self.search.controller.set_terms(SearchTerms::default());
        let filters_req = self
            .search
            .controller
            .set_filters(DiscoveryFilters::from_defaults(&defaults));
        let req = filters_req.or(terms_req).or_else(|| {
            matches!(
                self.search.controller.status(),
                DiscoveryStatus::Idle | DiscoveryStatus::Failed { .. }
            )
            .then(|| self.search.controller.refresh())
        });
        match req {
            Some(req) => self.reload_gallery(GalleryKind::Search, req),
            None => Task::none(),
        }
    }

    fn cache_cap_feedback_error(&mut self, message: impl Into<String>) {
        self.cache_cap_feedback = Some((true, message.into()));
    }

    fn apply_cache_cap(&mut self) -> Task<Message> {
        if self.cache_cap_in_flight.is_some() {
            return Task::none();
        }
        let cap_bytes = match parse_cache_cap_gb(&self.cache_cap_input) {
            Ok(bytes) => bytes,
            Err(message) => {
                self.cache_cap_feedback_error(message);
                return Task::none();
            }
        };
        if let Err(err) = SessionManager::validate_cache_cap_request(cap_bytes) {
            self.cache_cap_feedback_error(describe_cache_cap_error(&err));
            return Task::none();
        }
        let Some(cache) = self.cache.clone() else {
            // No live cache: keep the preference for the next time the cache opens.
            match self.session.commit_cache_cap(cap_bytes) {
                Ok(applied) => {
                    self.cache_cap_input = format_cap_gb(applied);
                    self.cache_cap_feedback = Some((
                        false,
                        format!(
                            "Saved {} GB. It applies the next time the image cache opens.",
                            format_cap_gb(applied)
                        ),
                    ));
                }
                Err(err) => self.cache_cap_feedback_error(err.to_string()),
            }
            return Task::none();
        };
        let op_id = self.allocate_op_id();
        self.cache_cap_in_flight = Some(op_id);
        self.cache_cap_feedback = None;
        Task::perform(
            async move { cache.set_cap(cap_bytes).await },
            move |result| Message::CacheCapApplied {
                op_id,
                cap_bytes,
                result,
            },
        )
    }

    fn finish_cache_cap(
        &mut self,
        op_id: u64,
        cap_bytes: u64,
        result: Result<(), CacheError>,
    ) -> Task<Message> {
        if self.cache_cap_in_flight != Some(op_id) {
            return Task::none();
        }
        self.cache_cap_in_flight = None;
        match result {
            Ok(()) => {
                let previous = self.session.local_preferences().cache_cap_bytes;
                match self.session.commit_cache_cap(cap_bytes) {
                    Ok(applied) => {
                        self.cache_cap_input = format_cap_gb(applied);
                        self.cache_cap_feedback = Some((
                            false,
                            format!("Image cache size set to {} GB.", format_cap_gb(applied)),
                        ));
                        self.request_cache_stats()
                    }
                    Err(err) => {
                        self.cache_cap_feedback_error(format!(
                            "{err}. The previous size ({} GB) stays in effect.",
                            format_cap_gb(previous)
                        ));
                        // The actor already accepted the new cap; put the old one back.
                        match self.cache.clone() {
                            Some(cache) => Task::perform(
                                async move {
                                    let _ = cache.set_cap(previous).await;
                                },
                                |()| Message::RefreshCacheStats,
                            ),
                            None => Task::none(),
                        }
                    }
                }
            }
            Err(CacheError::CapReductionRejected { requested, charged }) => {
                self.cache_cap_feedback_error(format!(
                    "Cannot lower the cache to {} yet: {} is still in use by active writes or pending deletions. Try again shortly.",
                    format_size(requested),
                    format_size(charged)
                ));
                self.request_cache_stats()
            }
            Err(CacheError::CapExceedsHardMax { .. }) => {
                self.cache_cap_feedback_error(describe_cache_cap_error(
                    &CacheCapError::ExceedsHardMax {
                        requested: cap_bytes,
                        hard_max: HARD_MAX_CACHE_CAP_BYTES,
                    },
                ));
                Task::none()
            }
            Err(err) => {
                self.cache_cap_feedback_error(format!("Could not change the cache size: {err}"));
                Task::none()
            }
        }
    }

    fn gallery_hover_state(&self, kind: GalleryKind) -> (Option<usize>, f32) {
        let hovered = self
            .hovered_tile
            .and_then(|(k, idx)| (k == kind).then_some(idx));
        let scale = if hovered.is_none() {
            1.0
        } else if self.effective_reduce_motion() {
            1.035
        } else {
            self.hover_anim.interpolate(1.0, 1.035, self.hover_anim_now)
        };
        (hovered, scale)
    }

    fn selected_gallery_wallpaper(&self, kind: GalleryKind) -> Option<&Wallpaper> {
        let idx = self.gallery_selected(kind)?;
        let summary = self.gallery_items(kind).get(idx)?;
        Some(self.inspector_cache.get(&summary.id).unwrap_or(summary))
    }

    fn inspector_download(&self, id: &WallpaperId) -> DetailDownloadView<'_> {
        if let Some(detail) = self
            .detail
            .as_ref()
            .filter(|detail| detail.wallpaper_id == *id)
        {
            return detail.download.view();
        }
        if let Some(save) = self.background_saves.iter().find(|save| save.id == *id) {
            return DetailDownloadView::Downloading {
                target: &save.target,
                bytes_written: save.bytes_written,
                total_bytes: save.total_bytes,
            };
        }
        self.inspector_save_results
            .iter()
            .find(|(saved, _)| saved == id)
            .map_or(DetailDownloadView::Idle, |(_, download)| download.view())
    }

    fn detail_view_state(&self, is_guest: bool) -> DetailViewState<'_> {
        let Some(detail) = &self.detail else {
            unreachable!("Route::Detail always holds DetailState");
        };
        let (metadata_loading, metadata_error) = match &detail.metadata {
            DetailMetadataState::Loading { .. } => (true, None),
            DetailMetadataState::Loaded(_) => (false, None),
            DetailMetadataState::Failed { error, .. } => (false, Some(error)),
        };
        let preview = match &detail.preview {
            DetailPreviewState::Idle => DetailPreviewView::Loading {
                fallback_used: false,
            },
            DetailPreviewState::Loading { fallback_used, .. } => DetailPreviewView::Loading {
                fallback_used: *fallback_used,
            },
            DetailPreviewState::Loaded {
                handle,
                stale,
                fallback_used,
            } => DetailPreviewView::Loaded {
                handle,
                stale: *stale,
                fallback_used: *fallback_used,
            },
            DetailPreviewState::Failed { message } => DetailPreviewView::Failed {
                message: message.as_str(),
            },
        };
        let download = detail.download.view();
        let items = self.gallery_items(detail.return_to);
        let current_pos = items.iter().position(|w| w.id == detail.wallpaper_id);
        let can_step_prev = current_pos.is_some_and(|idx| idx > 0);
        let can_step_next = current_pos.is_some_and(|idx| idx + 1 < items.len());
        let wallpaper = detail.wallpaper();
        let default_filename = detail.full_wallpaper().map(default_download_filename);
        DetailViewState {
            wallpaper_id: &detail.wallpaper_id,
            return_to: detail.return_to,
            metadata_loading,
            metadata_error,
            wallpaper,
            has_full_metadata: detail.full_wallpaper().is_some(),
            is_guest,
            offline_cached_visible: self.detail_offline_cached_visible(),
            compact_layout: self.layout.is_compact_width() || self.layout.compact_height,
            compact_height: self.layout.compact_height,
            narrow_toolbar: self.layout.window_width < views::detail::NARROW_TOOLBAR_WIDTH,
            back_focus_id: &self.detail_back_focus_id,
            save_focus_id: &self.detail_save_focus_id,
            preview,
            blurred_backdrop: detail.blurred_backdrop.as_ref(),
            actual_pixels: self.detail_actual_pixels,
            device_pixel_ratio: self.scale_factor() * self.os_scale_factor,
            can_step_prev,
            can_step_next,
            web_tools_expanded: self.detail_web_tools_expanded,
            solid_fallback: !self.glass_appearance().shader_chrome(),
            download,
            default_filename,
            copy_feedback: detail.copy_feedback.as_deref(),
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        // Widgets built below (page scrollers, overlays) read this to ease or land at once.
        crate::widgets::motion::set_reduced(self.effective_reduce_motion());
        let compact_width = self.layout.is_compact_width();
        let glass_ctx = self.glass_ctx();
        // One switch for every shader: high contrast, frosted fallback and the kill switch all
        // draw CPU gradients and quads, so no WGSL (glass or aurora) runs.
        let solid_fallback = !self.glass_appearance().shader_chrome();
        let nav_padding = if compact_width { [6, 9] } else { [8, 13] };
        let nav_text_size: u32 = if compact_width { 12 } else { 13 };
        let nav_spacing = if compact_width { 6 } else { 8 };

        let scope = self.session.scope();
        let is_guest = matches!(scope.kind, SessionKind::Guest);
        let selectable = selectable_purity(&scope, self.session.user_settings());
        let similarity_handoff_id = self.similarity_context.as_ref().and_then(|ctx| {
            (ctx.denied
                && ctx.scope == scope
                && ctx.generation == self.search.controller.generation())
            .then_some(&ctx.wallpaper_id)
        });

        let (home_hovered, home_scale) = self.gallery_hover_state(GalleryKind::Home);
        let (search_hovered, search_scale) = self.gallery_hover_state(GalleryKind::Search);
        let (coll_hovered, coll_scale) = self.gallery_hover_state(GalleryKind::Collections);
        let (tag_hovered, tag_scale) = self.gallery_hover_state(GalleryKind::Tag);
        let (uploader_hovered, uploader_scale) = self.gallery_hover_state(GalleryKind::Uploader);

        let body = match &self.route {
            Route::Home => views::home::view(views::home::HomeViewState {
                controller: &self.home.controller,
                scrollable_id: &self.home.scrollable_id,
                gallery_focus_id: &self.home.focus_id,
                retry_focus_id: &self.home.retry_focus_id,
                metrics: &self.home.metrics,
                selected: self.home.selected,
                hovered: home_hovered,
                hover_scale: home_scale,
                tile_fit_cover: self.ui_prefs.tile_fit_cover,
                always_show_meta: self.ui_prefs.always_show_tile_meta,
                solid_fallback,
                glass: glass_ctx,
                is_guest,
                offline_cached_visible: self.gallery_offline_cached_visible(GalleryKind::Home),
                site_gaps_expanded: self.home_site_gaps_expanded,
                compact_height: self.layout.compact_height,
                compact_width,
                compact_links_drawer_max: views::compact_drawer_max(
                    self.compact_drawer_region_height(),
                    views::home::HOME_LINKS_DRAWER_MAX_COMPACT,
                    views::home::LINKS_DRAWER_CHROME,
                ),
                thumbnail_state: |wallpaper| self.home.thumbnail_state(&wallpaper.id),
            }),
            Route::Search => views::search::view(views::search::SearchViewState {
                query_input: &self.search_query_input,
                filters_expanded: self.search_filters_expanded,
                filters_button_id: &self.search_filters_button_id,
                search_button_id: &self.search_button_id,
                clear_button_id: &self.search_clear_button_id,
                input_ids: &self.search_input_ids,
                is_guest,
                offline_cached_visible: self.gallery_offline_cached_visible(GalleryKind::Search),
                compact_width,
                compact_height: self.layout.compact_height,
                similarity_handoff_id,
                filters_modified: *self.search.controller.filters()
                    != DiscoveryFilters::from_defaults(&self.session.browse_defaults()),
                filter_error: self.search_filter_error.as_deref(),
                controller: &self.search.controller,
                scrollable_id: &self.search.scrollable_id,
                gallery_focus_id: &self.search.focus_id,
                retry_focus_id: &self.search.retry_focus_id,
                clear_filters_focus_id: &self.search_clear_filters_focus_id,
                metrics: &self.search.metrics,
                selected: self.search.selected,
                hovered: search_hovered,
                hover_scale: search_scale,
                tile_fit_cover: self.ui_prefs.tile_fit_cover,
                always_show_meta: self.ui_prefs.always_show_tile_meta,
                solid_fallback,
                thumbnail_state: |wallpaper| self.search.thumbnail_state(&wallpaper.id),
            }),
            Route::Collections => {
                views::collections::view(views::collections::CollectionsViewState {
                    controller: &self.collections.controller,
                    username_input: &self.collections_username_input,
                    username_input_id: &self.collections_username_input_id,
                    username_error: self.collections_username_error.as_deref(),
                    selectable_purity: selectable,
                    is_guest,
                    offline_cached_visible: self
                        .gallery_offline_cached_visible(GalleryKind::Collections),
                    compact_width,
                    compact_height: self.layout.compact_height,
                    compact_options_open: self.compact_options_open(),
                    options_drawer_max: self
                        .compact_options_drawer_max(views::collections::OPEN_OPTIONS_CHROME),
                    refresh_busy: self.refresh_in_flight.is_some(),
                    scrollable_id: &self.collections.scrollable_id,
                    gallery_focus_id: &self.collections.focus_id,
                    retry_focus_id: &self.collections.retry_focus_id,
                    metrics: &self.collections.metrics,
                    selected_tile: self.collections.selected,
                    hovered: coll_hovered,
                    hover_scale: coll_scale,
                    tile_fit_cover: self.ui_prefs.tile_fit_cover,
                    always_show_meta: self.ui_prefs.always_show_tile_meta,
                    solid_fallback,
                    thumbnail_state: |wallpaper| self.collections.thumbnail_state(&wallpaper.id),
                })
            }
            Route::Tag(_) => views::tag::view(views::tag::TagViewState {
                controller: &self.tag.controller,
                back_label: self.back_label_for_stack(),
                selectable_purity: selectable,
                is_guest,
                offline_cached_visible: self.gallery_offline_cached_visible(GalleryKind::Tag),
                compact_height: self.layout.compact_height,
                compact_options_open: self.compact_options_open(),
                options_drawer_max: self.compact_options_drawer_max(views::TOOLBAR_DRAWER_CHROME),
                scrollable_id: &self.tag.scrollable_id,
                gallery_focus_id: &self.tag.focus_id,
                retry_focus_id: &self.tag.retry_focus_id,
                metrics: &self.tag.metrics,
                selected: self.tag.selected,
                hovered: tag_hovered,
                hover_scale: tag_scale,
                tile_fit_cover: self.ui_prefs.tile_fit_cover,
                always_show_meta: self.ui_prefs.always_show_tile_meta,
                solid_fallback,
                thumbnail_state: |wallpaper| self.tag.thumbnail_state(&wallpaper.id),
            }),
            Route::Uploader(_) => views::uploader::view(views::uploader::UploaderViewState {
                controller: &self.uploader.controller,
                back_label: self.back_label_for_stack(),
                selectable_purity: selectable,
                is_guest,
                offline_cached_visible: self.gallery_offline_cached_visible(GalleryKind::Uploader),
                compact_height: self.layout.compact_height,
                compact_options_open: self.compact_options_open(),
                options_drawer_max: self.compact_options_drawer_max(views::TOOLBAR_DRAWER_CHROME),
                scrollable_id: &self.uploader.scrollable_id,
                gallery_focus_id: &self.uploader.focus_id,
                retry_focus_id: &self.uploader.retry_focus_id,
                metrics: &self.uploader.metrics,
                selected: self.uploader.selected,
                hovered: uploader_hovered,
                hover_scale: uploader_scale,
                tile_fit_cover: self.ui_prefs.tile_fit_cover,
                always_show_meta: self.ui_prefs.always_show_tile_meta,
                solid_fallback,
                thumbnail_state: |wallpaper| self.uploader.thumbnail_state(&wallpaper.id),
            }),
            Route::Detail(_) => views::detail::view(self.detail_view_state(is_guest)),
            Route::Account => views::account::view(views::account::AccountViewState {
                session: &self.session,
                username_input: &self.username_input,
                api_key_input: &self.api_key_input,
                sign_in_error: self.sign_in_error.as_deref(),
                sign_in_busy: self.sign_in_in_flight.is_some(),
                refresh_busy: self.refresh_in_flight.is_some(),
                content_width: self.layout.body_width(),
            }),
            Route::Settings => views::settings::view(views::settings::SettingsViewState {
                content_width: self.layout.body_width(),
                paths: &self.paths,
                session: &self.session,
                ui_prefs: &self.ui_prefs,
                active_section: self.settings_active_section,
                vibrancy_active: glass_ctx.appearance.dwm_active,
                glass_mode: glass_ctx.appearance.mode,
                system_reduced_motion: self.system_reduced_motion,
                proxy_mode: self.proxy_mode,
                proxy_url_input: &self.proxy_url_input,
                proxy_feedback: self.proxy_feedback.as_ref(),
                cache_available: self.cache.is_some(),
                cache_cap_input: &self.cache_cap_input,
                cache_cap_feedback: self.cache_cap_feedback.as_ref(),
                cache_cap_busy: self.cache_cap_in_flight.is_some(),
                cache_stats: self.cache_stats.as_ref(),
                image_guard: &self.image_guard,
            }),
        };

        // The gutters, page header and any pane that is not itself scrollable sit outside the page
        // scrollable. The mouse area runs after its child, so it only sees wheel notches nothing
        // below consumed and hands them to the page scroller instead of letting the wheel go dead.
        let has_gallery = self.active_gallery_kind().is_some()
            && (self.route != Route::Collections
                || self.collections.controller.selected_collection().is_some());
        let readable_body = container(
            container(body)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(if matches!(self.route, Route::Settings | Route::Account) {
                    glass::PANE_INSET
                } else {
                    0.0
                })
                .style(crate::theme::reading_pane_style(
                    glass_ctx.appearance.dwm_active && !has_gallery,
                )),
        )
        .padding([
            self.layout.vertical_gutter as u16,
            self.layout.horizontal_gutter as u16,
        ])
        .width(Length::Fill)
        .height(Length::Fill);
        let content = Reveal::route(
            mouse_area(readable_body).on_scroll(Message::PageWheel),
            self.route_epoch,
            self.route_dir,
            self.effective_reduce_motion(),
            Color::BLACK,
        );

        let active_gallery = self.active_gallery_kind();
        let inspector_pane: Option<Element<'_, Message>> = if let Some(kind) = active_gallery
            && self.ui_prefs.inspector_open
        {
            let selected_wp = self.selected_gallery_wallpaper(kind);
            let (thumb, has_full, meta_loading) = match selected_wp {
                Some(wp) => {
                    let thumb = match kind {
                        GalleryKind::Home => self.home.thumbnail_state(&wp.id),
                        GalleryKind::Search => self.search.thumbnail_state(&wp.id),
                        GalleryKind::Collections => self.collections.thumbnail_state(&wp.id),
                        GalleryKind::Tag => self.tag.thumbnail_state(&wp.id),
                        GalleryKind::Uploader => self.uploader.thumbnail_state(&wp.id),
                    };
                    let has_full = self.inspector_cache.contains_key(&wp.id);
                    let loading = self
                        .inspector_in_flight
                        .as_ref()
                        .is_some_and(|(id, _)| *id == wp.id);
                    (thumb, has_full, loading)
                }
                None => (ThumbnailViewState::Loading, false, false),
            };
            let download = selected_wp.map_or(DetailDownloadView::Idle, |wp| {
                self.inspector_download(&wp.id)
            });
            Some(
                ViewFrame::collapsed(
                    !self.layout.inspector_docked,
                    views::inspector::view(views::inspector::InspectorViewState {
                        wallpaper: selected_wp,
                        thumb,
                        metadata_error: selected_wp.filter(|_| !has_full).and_then(|wp| {
                            self.inspector_error
                                .as_ref()
                                .filter(|(failed, _)| *failed == wp.id)
                                .map(|(_, msg)| msg.as_str())
                        }),
                        metadata_loading: meta_loading,
                        has_full_metadata: has_full,
                        download,
                        solid_fallback,
                        glass: glass_ctx,
                    }),
                )
                .into(),
            )
        } else {
            None
        };

        // `bar_height` is the title bar the discs are centred in and `parent_leading` the padding
        // already left of the controls, so every placement puts the first disc at the native
        // inset for its bar height.
        let caption_controls = |bar_height: f32, parent_leading: f32| {
            traffic_lights(
                self.traffic_lights_hovered,
                self.window_active,
                self.window_maximized,
                TrafficPlacement {
                    bar_height,
                    parent_leading,
                },
                Message::TrafficLightsHover,
                Message::WindowCloseRequested,
                Message::WindowMinimizeRequested,
                Some(Message::WindowToggleMaximizeRequested),
                self.hud_mounted()
                    .then_some((&self.snap_layout, self.scale_factor())),
            )
        };
        let sidebar_progress = self.sidebar_progress();
        let sidebar: Element<'_, Message> = if self.layout.sidebar_visible || sidebar_progress > 0.0
        {
            let account_badge = match self.session.active_account() {
                Some(acct) => ellipsize_username(&acct.username, 12),
                None => "Guest".to_string(),
            };

            let sidebar_nav = column![
                text("Library")
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_SECONDARY),
                sidebar_nav_item(
                    self.header_ids.home.clone(),
                    Icon::Artwork,
                    Route::Home.label(),
                    None,
                    self.route == Route::Home,
                    Message::Navigate(Route::Home),
                ),
                sidebar_nav_item(
                    self.header_ids.search.clone(),
                    Icon::Search,
                    "Search",
                    None,
                    self.route == Route::Search,
                    Message::Navigate(Route::Search),
                ),
                sidebar_nav_item(
                    self.header_ids.collections.clone(),
                    Icon::Folder,
                    "Collections",
                    None,
                    self.route == Route::Collections,
                    Message::Navigate(Route::Collections),
                ),
                Space::new().height(Length::Fixed(9.0)),
                text("Sources")
                    .size(11)
                    .font(FONT_SEMIBOLD)
                    .color(palette::TEXT_SECONDARY),
                sidebar_nav_item(
                    self.header_ids.wallhaven_hub_button.clone(),
                    Icon::Globe,
                    "On wallhaven.cc",
                    None,
                    self.active_overlay == Some(ActiveOverlay::WallhavenHub),
                    Message::ToggleWallhavenHub,
                ),
                Space::new().height(if self.layout.compact_height {
                    Length::Fixed(8.0)
                } else {
                    Length::Fill
                }),
                sidebar_nav_item(
                    self.header_ids.account.clone(),
                    Icon::User,
                    "Account",
                    Some(account_badge),
                    self.route == Route::Account,
                    Message::Navigate(Route::Account),
                ),
                sidebar_nav_item(
                    self.header_ids.settings.clone(),
                    Icon::Gear,
                    "Settings",
                    None,
                    self.route == Route::Settings,
                    Message::Navigate(Route::Settings),
                ),
            ]
            .spacing(3);
            let sidebar_nav: Element<'_, Message> = if self.layout.compact_height {
                scrollable(container(sidebar_nav).padding(4))
                    .style(crate::theme::slim_scrollable_style())
                    .into()
            } else {
                sidebar_nav.into()
            };
            // The sidebar floats as one glass panel inset from the window edge. The column keeps
            // its full `SIDEBAR_WIDTH` so the layout metrics stay valid.
            let nav_inset = SIDEBAR_PADDING - SIDEBAR_TITLE_INSET;
            let sidebar_panel = glass_panel(
                container(container(sidebar_nav).padding(iced::Padding {
                    top: 4.0,
                    right: nav_inset,
                    bottom: 0.0,
                    left: nav_inset,
                }))
                .padding(iced::Padding {
                    top: SIDEBAR_TITLE_INSET,
                    right: SIDEBAR_TITLE_INSET,
                    bottom: SIDEBAR_PADDING,
                    left: SIDEBAR_TITLE_INSET,
                })
                .width(Length::Fill)
                .height(Length::Fill),
                glass_ctx,
            )
            .radius(glass::RADIUS_PANEL)
            .large(true)
            .shadows(glass::SHADOW_PANEL);
            let sidebar = container(sidebar_panel)
                .padding(iced::Padding {
                    top: glass::FLOAT_INSET,
                    right: 0.0,
                    bottom: glass::FLOAT_INSET,
                    left: glass::FLOAT_INSET,
                })
                .width(Length::Fixed(SIDEBAR_WIDTH))
                .height(Length::Fill);
            Reveal::sidebar(
                ViewFrame::inert(!self.layout.sidebar_visible, sidebar),
                SIDEBAR_WIDTH,
                sidebar_progress,
            )
            .into()
        } else {
            Space::new().into()
        };

        let header: Element<'_, Message> = if self.layout.sidebar_visible {
            // The window is always undecorated: the title row carries the traffic lights.
            let mut top_toolbar = row![].spacing(8).align_y(Alignment::Center);
            top_toolbar = top_toolbar.push(caption_controls(
                UNIFIED_TITLEBAR_HEIGHT,
                glass::FLOAT_INSET,
            ));
            top_toolbar = top_toolbar.push(toolbar_icon_button(
                self.header_ids.sidebar_toggle.clone(),
                Icon::SidebarLeft,
                "Hide Sidebar (Ctrl+\\)",
                false,
                Some(Message::ToggleSidebar),
            ));
            top_toolbar = top_toolbar.push(window_drag_bar(
                text("Wallora")
                    .size(15)
                    .font(FONT_SEMIBOLD)
                    .width(Length::Fill)
                    .height(Length::Fixed(36.0))
                    .align_y(Alignment::Center),
                Message::WindowDragStart,
                Message::WindowToggleMaximizeRequested,
            ));
            let top_toolbar = top_toolbar
                .push(toolbar_pill_button(
                    self.header_ids.spotlight_button.clone(),
                    Icon::Search,
                    "Quick search",
                    self.active_overlay == Some(ActiveOverlay::Spotlight),
                    Some(Message::OpenSpotlight),
                ))
                .push(toolbar_pill_button(
                    self.header_ids.compact_menu_button.clone(),
                    Icon::Sliders,
                    "View",
                    self.active_overlay == Some(ActiveOverlay::CompactMenu),
                    Some(Message::ToggleCompactMenu),
                ));
            let toolbar_strip = container(top_toolbar)
                .padding([0, glass::FLOAT_INSET as u16])
                .center_y(Length::Fixed(UNIFIED_TITLEBAR_HEIGHT))
                .width(Length::Fill)
                .style(crate::theme::reading_tint_style(
                    glass_ctx.appearance.dwm_active,
                ));

            toolbar_strip.into()
        } else {
            let primary_nav = [
                (Route::Home, self.header_ids.home.clone()),
                (Route::Search, self.header_ids.search.clone()),
                (Route::Collections, self.header_ids.collections.clone()),
            ]
            .into_iter()
            .fold(row![].spacing(nav_spacing), |r, (route, id)| {
                let active = self.route == route;
                let btn = button(text(route.label()).size(nav_text_size).font(font_for_size(
                    nav_text_size,
                    if active { FONT_SEMIBOLD } else { FONT_MEDIUM },
                )))
                .padding(nav_padding)
                .style(pill_button_style(active));
                r.push(focusable_button_with_radius(
                    id,
                    btn,
                    Some(Message::Navigate(route)),
                    999.0,
                ))
            });

            let account_active = self.route == Route::Account;
            let tiny_header = self.layout.window_width < 500.0;
            let display_name = self
                .session
                .active_account()
                .map(|account| {
                    ellipsize_username(
                        &account.username,
                        if tiny_header {
                            8
                        } else {
                            self.layout.header_account_max_chars()
                        },
                    )
                })
                .unwrap_or_else(|| "Guest".to_string());
            let account_btn = focusable_button_with_radius(
                self.header_ids.account.clone(),
                button(
                    text(if tiny_header {
                        display_name
                    } else {
                        format!("Account: {display_name}")
                    })
                    .size(nav_text_size)
                    .font(font_for_size(
                        nav_text_size,
                        if account_active {
                            FONT_SEMIBOLD
                        } else {
                            FONT_MEDIUM
                        },
                    )),
                )
                .padding(nav_padding)
                .style(pill_button_style(account_active)),
                Some(Message::Navigate(Route::Account)),
                999.0,
            );

            let mut header_row = row![].spacing(nav_spacing).align_y(Alignment::Center);
            let separate_caption = self.separate_caption_row_for(&self.layout);
            let caption_inline = !separate_caption;
            let header_v = if self.layout.compact_height || compact_width {
                6.0
            } else {
                8.0
            };
            // The floating capsule sits inside this margin; the inner padding is the old header
            // padding minus it, so the header keeps its height.
            let margin_v = 3.0_f32.min(header_v);
            let margin_h = 6.0_f32.min(self.layout.horizontal_gutter);
            if caption_inline {
                // The row is as tall as its tallest control: the caption target, a nav pill
                // (vertical padding plus a 1.3 line-height label) or a 30 px toolbar button.
                let nav_pill_height = if compact_width {
                    2.0 * 6.0 + 1.3 * 12.0
                } else {
                    2.0 * 8.0 + 1.3 * 13.0
                };
                // Compact Quick search is present at every width.
                let row_height = CAPTION_TARGET_SIZE.max(nav_pill_height).max(30.0);
                header_row =
                    header_row.push(caption_controls(header_v * 2.0 + row_height, margin_h));
            }
            if self.layout.breakpoint == ShellBreakpoint::Expanded {
                header_row = header_row.push(toolbar_icon_button(
                    self.header_ids.sidebar_toggle.clone(),
                    Icon::SidebarLeft,
                    "Expand Sidebar (Ctrl+\\)",
                    false,
                    Some(Message::ToggleSidebar),
                ));
            } else if !compact_width {
                header_row = header_row.push(
                    text("Wallora")
                        .size(if self.layout.compact_height { 16 } else { 18 })
                        .font(FONT_SEMIBOLD)
                        .color(palette::ACCENT),
                );
            }
            if active_gallery.is_some() && self.layout.can_dock_inspector() {
                header_row = header_row.push(toolbar_icon_button(
                    self.header_ids.inspector_toggle.clone(),
                    Icon::InspectorRight,
                    "Toggle Live Inspector (I)",
                    self.ui_prefs.inspector_open,
                    Some(Message::ToggleInspector),
                ));
            }
            let spacer = Space::new().width(Length::Fill).height(Length::Fixed(28.0));
            header_row = header_row.push(primary_nav);
            header_row = header_row.push(window_drag_bar(
                spacer,
                Message::WindowDragStart,
                Message::WindowToggleMaximizeRequested,
            ));
            header_row = header_row.push(account_btn);
            if !self.layout.show_settings_in_menu() {
                header_row = header_row.push(focusable_button_with_radius(
                    self.header_ids.settings.clone(),
                    button(
                        text("Settings")
                            .size(nav_text_size)
                            .font(font_for_size(nav_text_size, FONT_MEDIUM)),
                    )
                    .padding(nav_padding)
                    .style(pill_button_style(self.route == Route::Settings)),
                    Some(Message::Navigate(Route::Settings)),
                    999.0,
                ));
            }
            header_row = header_row
                .push(toolbar_icon_button(
                    self.header_ids.spotlight_button.clone(),
                    Icon::Search,
                    "Quick search (Ctrl+K)",
                    false,
                    Some(Message::OpenSpotlight),
                ))
                .push(if tiny_header {
                    toolbar_icon_button(
                        self.header_ids.compact_menu_button.clone(),
                        Icon::Sliders,
                        "View options",
                        self.active_overlay == Some(ActiveOverlay::CompactMenu),
                        Some(Message::ToggleCompactMenu),
                    )
                } else {
                    toolbar_pill_button(
                        self.header_ids.compact_menu_button.clone(),
                        Icon::Sliders,
                        "View",
                        self.active_overlay == Some(ActiveOverlay::CompactMenu),
                        Some(Message::ToggleCompactMenu),
                    )
                });

            let mut header_rows = column![];
            if separate_caption {
                header_rows = header_rows.push(
                    row![
                        // The caption pads itself to the shared inset, so the row adds no left
                        // padding (a wider gutter would push the dots past it).
                        caption_controls(6.0 + CAPTION_TARGET_SIZE + 6.0, 0.0),
                        window_drag_bar(
                            Space::new().width(Length::Fill).height(CAPTION_TARGET_SIZE),
                            Message::WindowDragStart,
                            Message::WindowToggleMaximizeRequested,
                        ),
                    ]
                    .padding(iced::Padding {
                        top: 6.0,
                        bottom: 6.0,
                        right: self.layout.horizontal_gutter,
                        left: 0.0,
                    }),
                );
            }
            // One floating capsule. The outer margin plus the inner padding add up to the old
            // header padding, so the header keeps its height.
            let header_capsule = glass_panel(
                container(header_row)
                    .padding(iced::Padding {
                        top: header_v - margin_v,
                        bottom: header_v - margin_v,
                        right: self.layout.horizontal_gutter - margin_h,
                        left: if caption_inline {
                            0.0
                        } else {
                            self.layout.horizontal_gutter - margin_h
                        },
                    })
                    .width(Length::Fill),
                glass_ctx,
            )
            .radius(glass::RADIUS_PANEL)
            .large(false)
            .shadows(glass::SHADOW_CAPSULE);
            let header = container(header_capsule)
                .padding(iced::Padding {
                    top: margin_v,
                    bottom: margin_v,
                    right: margin_h,
                    left: margin_h,
                })
                .width(Length::Fill);
            header_rows = header_rows.push(header);

            header_rows.into()
        };

        // Keep the route and its state in the same slot when navigation reflows.
        let mut workspace_row = row![content].width(Length::Fill).height(Length::Fill);
        if let Some(inspector) = inspector_pane {
            workspace_row = workspace_row.push(inspector);
        }
        let base_shell = column![
            header,
            row![sidebar, workspace_row]
                .width(Length::Fill)
                .height(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill);

        // A session notice and a toast can be visible together: the notice no longer hides
        // queued toasts. Each pill owns its own lifetime, hover hold and dismiss control.
        let now = self.toast_now;
        let notice_pill =
            self.session
                .notice()
                .zip(self.notice_hud.as_ref())
                .map(|(notice, hud)| {
                    dynamic_island_hud(
                        hud.life.id,
                        hud_level_for(notice.level),
                        notice.message.as_str(),
                        self.header_ids.hud_dismiss.clone(),
                        Message::DismissNotice,
                        Message::PageWheel,
                        |held| Message::HudHover(HudSource::Notice, hud.life.id, held),
                        hud.life.alpha(now),
                        hud.life.rise(now),
                        glass_ctx,
                    )
                });
        let toast_pill = self.toast.as_ref().map(|toast| {
            dynamic_island_hud(
                toast.life.id,
                toast.level,
                toast.message.as_str(),
                self.header_ids.toast_dismiss.clone(),
                Message::DismissToast,
                Message::PageWheel,
                |held| Message::HudHover(HudSource::Toast, toast.life.id, held),
                toast.life.alpha(now),
                toast.life.rise(now),
                glass_ctx,
            )
        });

        // The base tint lets the Windows backdrop show through when native Acrylic/Mica is active.
        let inert_base = ViewFrame::inert(self.active_overlay.is_some(), base_shell);
        let mut root_layers: Vec<Element<'_, Message>> =
            vec![ambient_backdrop(glass_ctx), inert_base.into()];
        if self.hud_mounted() && (notice_pill.is_some() || toast_pill.is_some()) {
            // Keep each pill in its own slot when the other appears or expires.
            root_layers.push(
                column![
                    Space::new().height(Length::Fill),
                    notice_pill.unwrap_or_else(|| Space::new().into()),
                    toast_pill.unwrap_or_else(|| Space::new().into()),
                ]
                .width(Length::Fill)
                .height(Length::Fill)
                .into(),
            );
        }

        if let Some(active_overlay) = self.active_overlay {
            let overlay_card: Option<Element<'_, Message>> = match active_overlay {
                ActiveOverlay::CompactMenu => {
                    let title = row![
                        text("View options")
                            .size(16)
                            .font(FONT_SEMIBOLD)
                            .width(Length::Fill),
                        toolbar_icon_button(
                            self.header_ids.compact_menu_close.clone(),
                            Icon::Close,
                            "Close View options",
                            false,
                            Some(Message::DismissOverlay),
                        ),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center);
                    let mut controls = column![title].spacing(10);
                    if !self.layout.sidebar_visible && self.layout.show_settings_in_menu() {
                        controls = controls.push(sidebar_nav_item(
                            self.header_ids.compact_menu_settings.clone(),
                            Icon::Gear,
                            "Settings",
                            None,
                            self.route == Route::Settings,
                            Message::Navigate(Route::Settings),
                        ));
                    }
                    if active_gallery.is_some() {
                        controls = controls.push(
                            row![
                                text("Tile size").size(13).width(Length::Fill),
                                zoom_slider_pill(
                                    self.ui_prefs.tile_target_width_px,
                                    Message::SetTileTargetWidth
                                ),
                            ]
                            .spacing(10)
                            .align_y(Alignment::Center),
                        );
                        controls = controls.push(
                            row![
                                text("Thumbnail framing").size(13).width(Length::Fill),
                                crate::widgets::apple_chrome::thumbnail_framing_control(
                                    self.ui_prefs.tile_fit_cover,
                                    Id::new("view-option-fill"),
                                    self.header_ids.tile_fit_toggle.clone(),
                                    Message::SetTileFitMode,
                                ),
                            ]
                            .spacing(10)
                            .align_y(Alignment::Center),
                        );
                        if self.layout.can_dock_inspector() {
                            controls = controls.push(
                                row![
                                    text("Inspector").size(13).width(Length::Fill),
                                    segmented_control(
                                        vec![
                                            SegmentedItem {
                                                id: self.header_ids.inspector_toggle.clone(),
                                                label: "On",
                                                icon: None,
                                                active: self.ui_prefs.inspector_open,
                                                message: Message::SetInspectorVisible(true)
                                            },
                                            SegmentedItem {
                                                id: Id::new("view-option-inspector-off"),
                                                label: "Off",
                                                icon: None,
                                                active: !self.ui_prefs.inspector_open,
                                                message: Message::SetInspectorVisible(false)
                                            },
                                        ],
                                        true
                                    ),
                                ]
                                .spacing(10)
                                .align_y(Alignment::Center),
                            );
                        }
                    }
                    if !self.layout.sidebar_visible {
                        controls = controls.push(sidebar_nav_item(
                            self.header_ids.wallhaven_hub_button.clone(),
                            Icon::Globe,
                            "On wallhaven.cc",
                            None,
                            false,
                            Message::ToggleWallhavenHub,
                        ));
                    }
                    controls = controls.push(focusable_button_with_radius(
                        self.header_ids.shortcut_help_button.clone(),
                        button(
                            row![
                                text("Keyboard shortcuts").size(13).width(Length::Fill),
                                text("?").size(12).font(FONT_SEMIBOLD),
                            ]
                            .align_y(Alignment::Center),
                        )
                        .padding([7, 0])
                        .width(Length::Fill)
                        .style(crate::theme::sidebar_item_style(false)),
                        Some(Message::OpenShortcutHelp),
                        8.0,
                    ));
                    Some(sheet_card(controls, 14, 350.0))
                }
                ActiveOverlay::SearchFilters => self.search_filters_draft.as_ref().map(|draft| {
                    views::search::filters_overlay(views::search::SearchFiltersOverlayState {
                        draft,
                        terms: SearchTerms::raw(self.search_query_input.as_str()),
                        applied_filters: self.search.controller.filters(),
                        selectable_purity: selectable,
                        input_ids: &self.search_input_ids,
                        apply_focus_id: &self.search_filters_apply_focus_id,
                        clear_focus_id: &self.search_filters_clear_focus_id,
                        cancel_focus_id: &self.search_filters_cancel_focus_id,
                        close_focus_id: &self.search_filters_close_focus_id,
                        compact_width,
                    })
                }),
                ActiveOverlay::Spotlight => {
                    let mut quick_actions = vec![
                        (
                            Id::new("spotlight-go-browse"),
                            Icon::Artwork,
                            Route::Home.label(),
                            "Latest · Toplist · Random",
                            Message::Navigate(Route::Home),
                        ),
                        (
                            Id::new("spotlight-go-collections"),
                            Icon::Folder,
                            "Collections",
                            "Own & public collections",
                            Message::Navigate(Route::Collections),
                        ),
                        (
                            Id::new("spotlight-go-settings"),
                            Icon::Gear,
                            "Settings",
                            "Scale · Material · Cache",
                            Message::Navigate(Route::Settings),
                        ),
                    ];
                    if active_gallery.is_some() && self.layout.can_dock_inspector() {
                        quick_actions.push((
                            Id::new("spotlight-toggle-inspector"),
                            Icon::InspectorRight,
                            "Toggle Inspector",
                            "I",
                            Message::ToggleInspector,
                        ));
                    }
                    Some(spotlight_overlay(SpotlightViewState {
                        input_id: &self.spotlight_input_id,
                        close_id: &self.spotlight_close_id,
                        query: &self.spotlight_query,
                        on_query_change: Message::SpotlightQueryChanged,
                        on_submit: Message::SpotlightSubmit,
                        on_close: Message::DismissOverlay,
                        on_insert_token: Message::SpotlightInsertToken,
                        quick_actions,
                    }))
                }
                ActiveOverlay::ShortcutHelp => Some(shortcut_help_overlay(
                    self.shortcut_help_close_id.clone(),
                    Message::DismissOverlay,
                    compact_width,
                )),
                ActiveOverlay::WallhavenHub => {
                    let hot_handoff = UnsupportedFeature::HotSorting.hand_off();
                    let mut cards = column![
                        row![
                            icon(Icon::Globe, 18.0, palette::ACCENT),
                            text("Continue on wallhaven.cc")
                                .size(17)
                                .font(FONT_SEMIBOLD)
                                .color(palette::TEXT_PRIMARY)
                                .width(Length::Fill),
                            focusable_button_with_radius(
                                self.wallhaven_hub_close_id.clone(),
                                button(text("Close").size(12).font(FONT_SEMIBOLD))
                                    .padding([5, 12])
                                    .style(secondary_button_style()),
                                Some(Message::DismissOverlay),
                                8.0,
                            ),
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center),
                        handoff_disclosure_row(
                            Id::new("hub-gap-hot"),
                            UnsupportedFeature::HotSorting.title(),
                            UnsupportedFeature::HotSorting.explanation(),
                            hot_handoff.label,
                            Message::OpenUnsupportedFeature(UnsupportedFeature::HotSorting),
                        ),
                    ]
                    .spacing(10);
                    for action in SiteGapAction::ALL {
                        cards = cards.push(handoff_disclosure_row(
                            Id::from(format!("hub-gap-{action:?}")),
                            action.title(),
                            action.explanation(),
                            action.label(),
                            Message::OpenSiteGap(action),
                        ));
                    }
                    Some(sheet_card(cards, 20, 580.0))
                }
            };

            if let Some(card) = overlay_card {
                // Every sheet is one floating glass panel; the card inside paints nothing.
                let card: Element<'_, Message> = glass_panel(card, glass_ctx)
                    .radius(glass::RADIUS_SHEET)
                    .large(true)
                    .shadows(glass::SHADOW_SHEET)
                    .tint(glass::SHEET_TINT, glass::SHEET_TINT_STRENGTH)
                    .min_body_alpha(glass::SHEET_BODY_ALPHA)
                    .backdrop_blur(glass::BLUR_RADIUS)
                    .into();
                // Grow from the control that opened it: the View menu from the trailing toolbar
                // corner, every other sheet from the top centre.
                let reduced = self.effective_reduce_motion();
                let card: Element<'_, Message> = if active_overlay == ActiveOverlay::CompactMenu {
                    Reveal::grow(card, (1.0, 0.0), 0.94, -6.0, motion::SHORT, reduced).into()
                } else {
                    Reveal::grow(card, (0.5, 0.0), 0.96, 10.0, motion::MEDIUM, reduced).into()
                };
                if active_overlay == ActiveOverlay::CompactMenu {
                    // View is the trailing toolbar control in both headers. Align the panel's
                    // right edge with the trigger and leave the gallery undimmed for live changes.
                    let gutter = if self.layout.sidebar_visible {
                        glass::FLOAT_INSET
                    } else {
                        self.layout.horizontal_gutter
                    };
                    root_layers.push(
                        mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
                            .on_press(Message::DismissOverlay)
                            .into(),
                    );
                    root_layers.push(
                        container(iced::widget::opaque(card))
                            .width(Length::Fill)
                            .height(Length::Fill)
                            .padding(iced::Padding {
                                top: self.layout.header_height,
                                right: gutter,
                                left: gutter,
                                bottom: self.layout.vertical_gutter,
                            })
                            .align_x(Alignment::End)
                            .align_y(Alignment::Start)
                            .into(),
                    );
                } else {
                    let scrim = mouse_area(crate::widgets::motion::modal_scrim(
                        glass::SCRIM_ALPHA,
                        self.effective_reduce_motion() || self.system_high_contrast,
                    ))
                    .on_press(Message::DismissOverlay);

                    let modal_layer = container(iced::widget::opaque(card))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .padding([
                            self.layout.vertical_gutter as u16,
                            self.layout.horizontal_gutter as u16,
                        ])
                        .center_x(Length::Fill)
                        .center_y(Length::Fill);

                    root_layers.push(scrim.into());
                    root_layers.push(modal_layer.into());
                }
            }
        }

        if !self.window_maximized && self.window_id.is_some() {
            root_layers.push(window_resize_handles(Message::WindowDragResize));
        }
        iced::widget::Stack::with_children(root_layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    use wallora_core::domain::{
        AccountId, AspectRatio, CategoryMask, CollectionSummary, Dimensions, IdentityCheckOutcome,
        InMemoryCredentialStore, LocalPreferences, PurityMask, SearchMeta, SearchPage, SessionKind,
        SortOrder, Tag, Thumbs, UserSettings, UsernameVerification, Wallpaper,
    };
    use wallora_core::provider::{ImageClass, ProviderError};
    use wallora_core::services::cache::{CacheConnectivity, CacheKey, crc32_ieee};
    use wallora_core::services::{
        AccountRefreshPayload, CollectionItemsResponse, CollectionListResponse,
        CollectionListStatus, CollectionSource, CollectionUnsupportedAction,
        DetailUnsupportedAction, OwnItemsBlockedReason, PageResponse, SignInProbe,
        TagMetadataResponse, UnsupportedFeature,
    };

    use crate::message::DetailCopyTarget;

    struct TestPaths(AppPaths);

    impl TestPaths {
        fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("wallora-app-test-{}", AccountId::generate()));
            Self(AppPaths::from_roots(dir.join("config"), dir))
        }
    }

    impl Drop for TestPaths {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0.local_dir);
        }
    }

    fn test_app(paths: &TestPaths) -> WalloraApp {
        crate::design_fonts::register_for_headless_tests();
        let storage = Arc::new(SqliteStore::open(&paths.0.db_path()).expect("file-backed sqlite"));
        let creds = Arc::new(InMemoryCredentialStore::new());
        let session = SessionManager::restore(storage, creds.clone());
        let client = Arc::new(WallhavenClient::new(creds).expect("client"));
        let (mut app, _) = WalloraApp::from_runtime(paths.0.clone(), session, client, None);
        // Pin the OS motion preference so tests do not depend on the host
        // (CI runners report client-area animations as disabled).
        app.system_reduced_motion = false;
        app.system_transparency = true;
        app.system_high_contrast = false;
        app
    }

    fn cache_config(paths: &TestPaths) -> CacheConfig {
        CacheConfig::new(paths.0.cache_dir.clone(), SessionScope::guest(0))
    }

    /// Builds an app whose session is wired to a real cache actor, the same way `boot` does.
    fn test_app_with_cache(paths: &TestPaths, host: &Arc<CacheHost>) -> WalloraApp {
        let storage = Arc::new(SqliteStore::open(&paths.0.db_path()).expect("file-backed sqlite"));
        let creds = Arc::new(InMemoryCredentialStore::new());
        let cache = host.open(cache_config(paths)).expect("open cache");
        let session =
            SessionManager::restore_with_cache(storage, creds.clone(), Arc::new(cache.clone()));
        let client = Arc::new(WallhavenClient::new(creds).expect("client"));
        let (mut app, _) = WalloraApp::from_runtime(paths.0.clone(), session, client, Some(cache));
        // Pin the OS motion preference so tests do not depend on the host.
        app.system_reduced_motion = false;
        app.system_transparency = true;
        app.system_high_contrast = false;
        app
    }

    fn cache_stats(host: &CacheHost, app: &WalloraApp) -> CacheStats {
        let cache = app.cache.clone().expect("app has a cache");
        host.block_on(async move { cache.stats().await })
            .expect("stats task")
            .expect("cache stats")
    }

    /// Cache scope updates travel over a channel, so wait briefly for the actor to apply them.
    fn wait_for_cache_scope(host: &CacheHost, app: &WalloraApp) -> CacheStats {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let stats = cache_stats(host, app);
            if stats.current_scope == app.session.scope() || Instant::now() > deadline {
                return stats;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn sample_settings() -> UserSettings {
        UserSettings {
            thumb_size: "orig".to_string(),
            per_page: 32,
            purity: vec!["sfw".to_string(), "sketchy".to_string(), "nsfw".to_string()],
            categories: vec!["general".to_string(), "anime".to_string()],
            resolutions: vec!["2560x1440".to_string()],
            aspect_ratios: vec!["16x9".to_string()],
            toplist_range: Some("1w".to_string()),
            tag_blacklist: vec!["spoiler".to_string()],
            user_blacklist: Vec::new(),
            ai_art_filter: Some(1),
        }
    }

    #[test]
    fn sqlite_open_failure_keeps_app_guest_and_blocks_probes() {
        let paths = TestPaths::new();
        let db_path = paths.0.db_path();
        std::fs::create_dir_all(&db_path).unwrap();
        let host = CacheHost::new().expect("cache runtime");
        let (mut app, startup) = WalloraApp::boot(paths.0.clone(), Some(host.clone()));
        assert_eq!(startup.units(), 0);
        assert_eq!(app.session.scope().kind, SessionKind::Guest);
        assert!(
            app.session
                .notice()
                .unwrap()
                .message
                .contains("Sign-in is unavailable")
        );
        // Only the notice expiry timer: no sign-in work starts.
        assert_eq!(app.update(Message::SubmitSignIn).units(), 1);
        assert!(app.sign_in_in_flight.is_none());
        drop(app);
        host.shutdown();
        std::fs::remove_dir(db_path).unwrap();
    }

    #[test]
    fn navigation_switches_routes_including_account() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        assert_eq!(app.route, Route::Home);

        let _ = app.update(Message::Navigate(Route::Search));
        assert_eq!(app.route, Route::Search);

        let _ = app.update(Message::Navigate(Route::Account));
        assert_eq!(app.route, Route::Account);

        let _ = app.update(Message::Navigate(Route::Settings));
        assert_eq!(app.route, Route::Settings);

        let _ = app.update(Message::Navigate(Route::Home));
        assert_eq!(app.route, Route::Home);
    }

    #[test]
    fn message_debug_redacts_api_key_input() {
        let secret = "wh_synthetic_secret_never_log_me";
        let msg = Message::ApiKeyChanged(secret.to_string());
        let formatted = format!("{msg:?}");
        assert!(!formatted.contains(secret));
        assert!(formatted.contains("***"));
    }

    fn start_sign_in(app: &mut WalloraApp) -> (u64, SignInProbe) {
        assert!(app.update(Message::SubmitSignIn).units() > 0);
        let op = app.sign_in_in_flight.as_ref().unwrap();
        (
            op.id,
            SignInProbe {
                start_scope: op.scope.clone(),
                username: "alice".into(),
                api_key: SecretString::new("wh_synthetic_key_1"),
                user_settings: Some(sample_settings()),
                own_collections: Some(vec![CollectionSummary {
                    id: 1,
                    label: "Default".into(),
                    views: 0,
                    public: true,
                    count: 2,
                }]),
                verification: UsernameVerification::Verified,
            },
        )
    }

    fn sign_in(app: &mut WalloraApp, username: &str) {
        let (op_id, mut probe) = start_sign_in(app);
        probe.username = username.into();
        let _ = app.update(Message::SignInProbeFinished {
            op_id,
            result: Ok(probe),
        });
        assert_eq!(app.session.active_account().unwrap().username, username);
    }

    fn refresh_result(scope: SessionScope, unauthorized: bool) -> AccountRefreshPayload {
        AccountRefreshPayload {
            request_scope: scope,
            user_settings: if unauthorized {
                Err(ProviderError::Unauthorized)
            } else {
                Ok(sample_settings())
            },
            own_collections: if unauthorized {
                Err(ProviderError::Unauthorized)
            } else {
                Ok(Vec::new())
            },
            identity_outcome: None,
        }
    }

    #[test]
    fn successful_sign_in_retires_an_old_refresh_and_ignores_its_delayed_results() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        sign_in(&mut app, "alice");
        let refresh = Message::RefreshAccount { reverify: true };
        assert!(app.update(refresh.clone()).units() > 0);
        let old = app.refresh_in_flight.as_ref().unwrap();
        let (old_id, old_scope, old_handle) = (old.id, old.scope.clone(), old.handle.clone());

        sign_in(&mut app, "bob");
        assert!(old_handle.is_aborted());
        assert!(app.refresh_in_flight.is_none());
        assert!(app.update(refresh).units() > 0);
        let bob_op = app.refresh_in_flight.as_ref().unwrap().id;
        let bob_scope = app.session.scope();
        for unauthorized in [false, true] {
            let _ = app.update(Message::AccountRefreshFinished {
                op_id: old_id,
                payload: refresh_result(old_scope.clone(), unauthorized),
            });
            assert_eq!(app.session.scope(), bob_scope);
            assert_eq!(app.session.own_collections().unwrap().len(), 1);
            assert_eq!(app.refresh_in_flight.as_ref().unwrap().id, bob_op);
        }

        // A current upstream 401 still revokes Bob's session.
        let _ = app.update(Message::AccountRefreshFinished {
            op_id: bob_op,
            payload: refresh_result(bob_scope.clone(), true),
        });
        assert_eq!(
            app.session.scope(),
            SessionScope::guest(bob_scope.generation + 1)
        );
        assert!(app.refresh_in_flight.is_none());
    }

    #[test]
    fn failed_switch_preserves_the_current_refresh_owner() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        sign_in(&mut app, "alice");
        let refresh = Message::RefreshAccount { reverify: true };
        assert!(app.update(refresh.clone()).units() > 0);
        let op = app.refresh_in_flight.as_ref().unwrap();
        let (op_id, scope, handle) = (op.id, op.scope.clone(), op.handle.clone());
        let _ = app.update(Message::SwitchAccount(AccountId::generate()));
        assert_eq!(app.refresh_in_flight.as_ref().unwrap().id, op_id);
        assert!(!handle.is_aborted());
        assert_eq!(app.update(refresh).units(), 0);
        let _ = app.update(Message::AccountRefreshFinished {
            op_id,
            payload: refresh_result(scope.clone(), false),
        });
        assert_eq!(app.session.scope(), scope);
        assert!(app.refresh_in_flight.is_none());
        assert!(app.session.own_collections().unwrap().is_empty());
    }

    #[test]
    fn sign_in_failure_is_inline_on_account_and_a_notice_elsewhere() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::Navigate(Route::Account));

        let (op_id, _) = start_sign_in(&mut app);
        let error_message = SignInError::InvalidApiKey.to_string();
        let _ = app.update(Message::SignInProbeFinished {
            op_id,
            result: Err(SignInError::InvalidApiKey),
        });
        assert_eq!(app.sign_in_error.as_deref(), Some(error_message.as_str()));
        assert!(app.session.notice().is_none());

        let _ = app.update(Message::UsernameChanged("fixture".into()));
        assert!(app.sign_in_error.is_none());
        let (op_id, _) = start_sign_in(&mut app);
        let _ = app.update(Message::Navigate(Route::Home));
        let _ = app.update(Message::SignInProbeFinished {
            op_id,
            result: Err(SignInError::InvalidApiKey),
        });
        assert!(app.sign_in_error.is_none());
        assert_eq!(app.session.notice().unwrap().message, error_message);
    }

    #[test]
    fn sign_out_during_probe_aborts_it_and_ignores_a_queued_completion() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        sign_in(&mut app, "alice");
        let (op_id, probe) = start_sign_in(&mut app);
        let handle = app.sign_in_in_flight.as_ref().unwrap().handle.clone();
        let _ = app.update(Message::SignOut);
        assert!(handle.is_aborted());
        assert!(app.sign_in_in_flight.is_none());
        assert!(app.api_key_input.is_empty());
        let _ = app.update(Message::SignInProbeFinished {
            op_id,
            result: Ok(probe),
        });
        assert_eq!(app.session.scope().kind, SessionKind::Guest);
        assert!(app.session.accounts().is_empty());
    }

    #[test]
    fn settings_browser_failure_reaches_the_shell_notice() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        app.launch_browser = |url| {
            assert_eq!(url, WALLHAVEN_SETTINGS_URL);
            Err("synthetic launch failure".into())
        };
        let _ = app.update(Message::Navigate(Route::Settings));
        let _ = app.update(Message::OpenUpstreamSettings);
        assert_eq!(app.route, Route::Settings);
        assert!(
            app.session
                .notice()
                .unwrap()
                .message
                .contains("synthetic launch failure")
        );
        let _ = app.view();
    }

    #[test]
    fn proxy_update_keeps_single_client() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let initial_client_ptr = Arc::as_ptr(&app.client);
        let _ = app.update(Message::ProxyModeSelected(ProxyModeChoice::Manual));
        let _ = app.update(Message::ProxyUrlChanged("http://127.0.0.1:8888".into()));
        let _ = app.update(Message::ApplyProxy);
        assert_eq!(Arc::as_ptr(&app.client), initial_client_ptr);
        assert_eq!(
            app.client.proxy(),
            ProxyConfig::Manual("http://127.0.0.1:8888/".into())
        );
    }

    #[test]
    fn boot_opens_the_cache_at_cache_dir_with_the_persisted_cap() {
        let paths = TestPaths::new();
        let host = CacheHost::new().expect("cache runtime");
        {
            let storage = SqliteStore::open(&paths.0.db_path()).expect("sqlite");
            storage
                .save_local_preferences(&LocalPreferences {
                    cache_cap_bytes: 3_000_000_000,
                    ..LocalPreferences::default()
                })
                .expect("save preferences");
        }

        let (app, startup) = WalloraApp::boot(paths.0.clone(), Some(host.clone()));
        assert_eq!(startup.units(), 0);
        assert!(app.cache.is_some());
        assert!(paths.0.cache_dir.join("cache.lock").exists());
        assert_eq!(app.cache_cap_input, "3");
        let stats = wait_for_cache_scope(&host, &app);
        assert_eq!(stats.cap_bytes, 3_000_000_000);
        assert_eq!(stats.current_scope, app.session.scope());
        assert!(app.session.notice().is_none());
        assert_eq!(
            app.image_guard.decoded_bytes_budget(),
            wallora_core::services::DEFAULT_DECODED_BYTES_BUDGET
        );

        drop(app);
        host.shutdown();
    }

    #[test]
    fn session_scope_changes_reach_the_cache_through_the_wired_sink() {
        let paths = TestPaths::new();
        let host = CacheHost::new().expect("cache runtime");
        let mut app = test_app_with_cache(&paths, &host);
        assert_eq!(
            wait_for_cache_scope(&host, &app).current_scope,
            app.session.scope()
        );

        sign_in(&mut app, "alice");
        let signed_in = app.session.scope();
        assert!(matches!(signed_in.kind, SessionKind::Account(_)));
        assert_eq!(wait_for_cache_scope(&host, &app).current_scope, signed_in);

        let _ = app.update(Message::SignOut);
        assert_eq!(app.session.scope().kind, SessionKind::Guest);
        assert_eq!(
            wait_for_cache_scope(&host, &app).current_scope,
            app.session.scope()
        );

        drop(app);
        host.shutdown();
    }

    fn finish_with(app: &mut WalloraApp, host: &CacheHost, cap_bytes: u64) {
        let op_id = app.cache_cap_in_flight.expect("cap change in flight");
        let cache = app.cache.clone().expect("cache");
        let result = host
            .block_on(async move { cache.set_cap(cap_bytes).await })
            .expect("set_cap task");
        let _ = app.update(Message::CacheCapApplied {
            op_id,
            cap_bytes,
            result,
        });
    }

    #[test]
    fn cache_cap_changes_validate_persist_apply_and_reject_over_ten_gb() {
        let paths = TestPaths::new();
        let host = CacheHost::new().expect("cache runtime");
        let mut app = test_app_with_cache(&paths, &host);
        assert_eq!(app.cache_cap_input, "2");

        let _ = app.update(Message::CacheCapInputChanged("1.5".into()));
        assert!(app.update(Message::ApplyCacheCap).units() > 0);
        assert!(app.cache_cap_in_flight.is_some());
        // A second apply while one is in flight does nothing.
        assert_eq!(app.update(Message::ApplyCacheCap).units(), 0);
        finish_with(&mut app, &host, 1_500_000_000);
        assert!(app.cache_cap_in_flight.is_none());
        assert_eq!(
            app.session.local_preferences().cache_cap_bytes,
            1_500_000_000
        );
        assert_eq!(cache_stats(&host, &app).cap_bytes, 1_500_000_000);
        assert_eq!(app.cache_cap_input, "1.5");
        assert_eq!(
            app.cache_cap_feedback.as_ref().map(|(err, _)| *err),
            Some(false)
        );

        for (input, expected) in [
            ("10.000000001", "cannot exceed 10 GB"),
            ("999999999999", "cannot exceed 10 GB"),
            ("0", "greater than zero"),
            ("abc", "Enter the cache size"),
            ("", "Enter the cache size"),
        ] {
            let _ = app.update(Message::CacheCapInputChanged(input.into()));
            assert_eq!(app.update(Message::ApplyCacheCap).units(), 0, "{input:?}");
            assert!(app.cache_cap_in_flight.is_none());
            let (is_error, message) = app.cache_cap_feedback.clone().expect("feedback");
            assert!(
                is_error && message.contains(expected),
                "{input:?}: {message}"
            );
            assert_eq!(
                app.session.local_preferences().cache_cap_bytes,
                1_500_000_000
            );
            assert_eq!(cache_stats(&host, &app).cap_bytes, 1_500_000_000);
        }

        // Exactly 10 GB is the hard maximum and is accepted.
        let _ = app.update(Message::CacheCapInputChanged("10".into()));
        assert!(app.update(Message::ApplyCacheCap).units() > 0);
        finish_with(&mut app, &host, 10_000_000_000);
        assert_eq!(
            app.session.local_preferences().cache_cap_bytes,
            10_000_000_000
        );
        assert_eq!(cache_stats(&host, &app).cap_bytes, 10_000_000_000);
        let _ = app.view();

        drop(app);
        host.shutdown();
    }

    #[test]
    fn live_cap_rejection_and_stale_completions_leave_the_preference_alone() {
        let paths = TestPaths::new();
        let host = CacheHost::new().expect("cache runtime");
        let mut app = test_app_with_cache(&paths, &host);

        let _ = app.update(Message::CacheCapInputChanged("0.0000005".into()));
        assert!(app.update(Message::ApplyCacheCap).units() > 0);
        let op_id = app.cache_cap_in_flight.unwrap();

        // A completion for another operation is ignored.
        let _ = app.update(Message::CacheCapApplied {
            op_id: op_id + 100,
            cap_bytes: 500,
            result: Ok(()),
        });
        assert_eq!(app.cache_cap_in_flight, Some(op_id));
        assert_eq!(
            app.session.local_preferences().cache_cap_bytes,
            2_000_000_000
        );

        let _ = app.update(Message::CacheCapApplied {
            op_id,
            cap_bytes: 500,
            result: Err(CacheError::CapReductionRejected {
                requested: 500,
                charged: 700,
            }),
        });
        assert!(app.cache_cap_in_flight.is_none());
        let (is_error, message) = app.cache_cap_feedback.clone().expect("feedback");
        assert!(is_error && message.contains("still in use"), "{message}");
        assert_eq!(
            app.session.local_preferences().cache_cap_bytes,
            2_000_000_000
        );
        assert_eq!(cache_stats(&host, &app).cap_bytes, 2_000_000_000);

        drop(app);
        host.shutdown();
    }

    #[test]
    fn cache_open_failure_is_a_non_fatal_warning_and_the_cap_still_saves() {
        let paths = TestPaths::new();
        let host = CacheHost::new().expect("cache runtime");
        // Another cache (for example a second window) already owns the root lock.
        let _owner = host.open(cache_config(&paths)).expect("first cache owner");

        let (mut app, startup) = WalloraApp::boot(paths.0.clone(), Some(host.clone()));
        assert_eq!(startup.units(), 0);
        assert!(app.cache.is_none());
        assert_eq!(app.session.scope().kind, SessionKind::Guest);
        assert!(
            app.session
                .notice()
                .unwrap()
                .message
                .contains("Another Wallora window is using the image cache")
        );
        assert_eq!(app.session.notice().unwrap().level, NoticeLevel::Warning);
        // The only task is the one-shot expiry timer armed for the new notice.
        assert_eq!(app.update(Message::Navigate(Route::Settings)).units(), 1);
        let _ = app.view();

        let _ = app.update(Message::CacheCapInputChanged("2.5".into()));
        // The cap saves in place; the only task is the expiry timer for the new info notice.
        assert_eq!(app.update(Message::ApplyCacheCap).units(), 1);
        assert_eq!(
            app.session.local_preferences().cache_cap_bytes,
            2_500_000_000
        );
        let (is_error, message) = app.cache_cap_feedback.clone().expect("feedback");
        assert!(!is_error && message.contains("next time"), "{message}");
        let _ = app.update(Message::CacheCapInputChanged("11".into()));
        let _ = app.update(Message::ApplyCacheCap);
        assert_eq!(
            app.session.local_preferences().cache_cap_bytes,
            2_500_000_000
        );

        drop(app);
        host.shutdown();
    }

    #[test]
    fn missing_cache_runtime_is_also_only_a_warning() {
        let paths = TestPaths::new();
        let (app, startup) = WalloraApp::boot(paths.0.clone(), None);
        assert_eq!(startup.units(), 0);
        assert!(app.cache.is_none());
        assert!(
            app.session
                .notice()
                .unwrap()
                .message
                .contains("could not be started")
        );
    }

    #[test]
    fn host_shutdown_stops_the_cache_and_releases_the_root_lock() {
        let paths = TestPaths::new();
        let host = CacheHost::new().expect("cache runtime");
        let app = test_app_with_cache(&paths, &host);
        let cache = app.cache.clone().expect("cache");

        host.shutdown();
        host.shutdown();
        let probe = cache.clone();
        let after = host
            .block_on(async move { probe.stats().await })
            .expect("stats task");
        assert_eq!(after, Err(CacheError::ShuttingDown));

        // The orderly shutdown released the lock, so a fresh start can take it again.
        let second = CacheHost::new().expect("second runtime");
        let reopened = second.open(cache_config(&paths)).expect("lock released");
        drop(reopened);
        second.shutdown();
    }

    #[test]
    fn settings_view_shows_cache_status_and_tolerates_stat_failures() {
        let paths = TestPaths::new();
        let host = CacheHost::new().expect("cache runtime");
        let mut app = test_app_with_cache(&paths, &host);
        let _ = app.update(Message::Navigate(Route::Settings));
        let _ = app.view();

        let stats = cache_stats(&host, &app);
        let _ = app.update(Message::CacheStatsLoaded(Ok(stats.clone())));
        assert_eq!(app.cache_stats, Some(stats.clone()));
        let _ = app.update(Message::CacheStatsLoaded(Err(CacheError::ShuttingDown)));
        assert_eq!(app.cache_stats, Some(stats));
        let _ = app.view();

        drop(app);
        host.shutdown();
    }

    fn sample_wallpaper(id: &str, purity: Purity) -> Wallpaper {
        Wallpaper {
            id: WallpaperId::new(id),
            url: format!("https://wallhaven.cc/w/{id}"),
            short_url: None,
            uploader: None,
            views: 10,
            favorites: 2,
            source: String::new(),
            purity,
            category: Category::General,
            dimension_x: 1920,
            dimension_y: 1080,
            resolution: "1920x1080".to_string(),
            ratio: "1.78".to_string(),
            file_size: 1234,
            file_type: "image/jpeg".to_string(),
            created_at: "2026-01-01 00:00:00".to_string(),
            colors: Vec::new(),
            path: format!("https://w.wallhaven.cc/full/{id}.jpg"),
            thumbs: Thumbs {
                large: format!("https://th.wallhaven.cc/lg/{id}.jpg"),
                original: format!("https://th.wallhaven.cc/orig/{id}.jpg"),
                small: format!("https://th.wallhaven.cc/small/{id}.jpg"),
            },
            tags: Vec::new(),
        }
    }

    fn sample_page(
        ids: &[&str],
        current_page: u32,
        last_page: u32,
        seed: Option<&str>,
    ) -> SearchPage {
        SearchPage {
            data: ids
                .iter()
                .map(|id| sample_wallpaper(id, Purity::Sfw))
                .collect(),
            meta: SearchMeta {
                current_page,
                last_page,
                per_page: ids.len().max(1) as u32,
                total: u64::from(last_page) * 24,
                query: None,
                seed: seed.map(str::to_string),
            },
        }
    }

    fn deliver_page(
        app: &mut WalloraApp,
        kind: GalleryKind,
        page: u32,
        result: Result<SearchPage, ProviderError>,
    ) -> Task<Message> {
        let generation = app.gallery(kind).controller.generation();
        let scope = app.session.scope();
        app.update(Message::DiscoveryPageLoaded {
            kind,
            response: Box::new(PageResponse {
                generation,
                scope,
                page,
                result,
            }),
        })
    }

    fn sample_loaded_thumb(stale: bool) -> LoadedThumbnail {
        LoadedThumbnail {
            handle: iced_image::Handle::from_rgba(1, 1, vec![255, 128, 0, 255]),
            stale,
            source: ImageSource::Network,
        }
    }

    fn deliver_thumb(
        app: &mut WalloraApp,
        kind: GalleryKind,
        id: &str,
        result: Result<LoadedThumbnail, ImagePipelineError>,
    ) -> Task<Message> {
        let id = WallpaperId::new(id);
        let attempt = in_flight_attempt(app, kind, &id);
        let (generation, _) = app.gallery_generation_and_thumbnails_mut(kind);
        let scope = app.session.scope();
        app.update(Message::ThumbnailLoaded {
            kind,
            attempt,
            generation,
            scope,
            id,
            result,
        })
    }

    /// The attempt id of `id`'s in-flight thumbnail request (0 when none is in flight).
    fn in_flight_attempt(app: &mut WalloraApp, kind: GalleryKind, id: &WallpaperId) -> u64 {
        let (_, thumbnails) = app.gallery_generation_and_thumbnails_mut(kind);
        match thumbnails.get(id) {
            Some(ThumbnailEntry::InFlight { attempt, .. }) => *attempt,
            _ => 0,
        }
    }

    #[test]
    fn boot_interactive_starts_home_latest_load() {
        let paths = TestPaths::new();
        let (app, startup) = WalloraApp::boot_interactive(paths.0.clone(), None);
        assert!(startup.units() > 0);
        assert_eq!(app.route, Route::Home);
        assert_eq!(app.home.controller.view(), DiscoveryView::Latest);
        assert_eq!(*app.home.controller.status(), DiscoveryStatus::Loading);
        assert_eq!(app.home.page_in_flight.as_ref().map(|p| p.page), Some(1));
        let q = app.home.controller.query_for_page(1);
        assert_eq!(q.sorting, Some(Sorting::DateAdded));
        assert_eq!(q.purity, Some(PurityMask::SFW_ONLY));
        assert_eq!(q.categories, Some(CategoryMask::ALL));
        assert_eq!(*app.search.controller.status(), DiscoveryStatus::Idle);
    }

    #[test]
    fn home_switches_latest_toplist_range_and_random_seed_lifecycle() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        assert!(app.ensure_route_loaded(Route::Home).units() > 0);
        let latest_gen = app.home.controller.generation();
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["l1", "l2"], 1, 3, None)),
        );
        assert_eq!(app.home.controller.items().len(), 2);
        let _ = app.view();

        // Switch to Toplist (defaults to 1M for Guest).
        assert!(app.update(Message::HomeSelectToplist).units() > 0);
        assert!(app.home.controller.generation() > latest_gen);
        assert_eq!(
            app.home.controller.view(),
            DiscoveryView::Toplist {
                range: TopRange::OneMonth
            }
        );
        let toplist_q = app.home.controller.query_for_page(1);
        assert_eq!(toplist_q.sorting, Some(Sorting::Toplist));
        assert_eq!(toplist_q.top_range, Some(TopRange::OneMonth));
        assert!(app.home.controller.items().is_empty());

        // Change Toplist range to 1w.
        assert!(
            app.update(Message::HomeSelectTopRange(TopRange::OneWeek))
                .units()
                > 0
        );
        assert_eq!(app.home_toplist_range, TopRange::OneWeek);
        assert_eq!(
            app.home.controller.query_for_page(1).top_range,
            Some(TopRange::OneWeek)
        );
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["t1", "t2"], 1, 2, None)),
        );
        let _ = app.view();

        // Switch to Random: page 1 has no seed, adopts meta.seed, keeps it for page 2, resets on refresh.
        assert!(app.update(Message::HomeSelectRandom).units() > 0);
        assert_eq!(app.home.controller.view(), DiscoveryView::Random);
        assert!(app.home.controller.query_for_page(1).seed.is_none());
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["r1", "r2"], 1, 3, Some("seed42"))),
        );
        assert_eq!(app.home.controller.seed(), Some("seed42"));
        assert_eq!(
            app.home.controller.query_for_page(2).seed.as_deref(),
            Some("seed42")
        );
        let _ = app.view();

        let prev_gen = app.home.controller.generation();
        assert!(
            app.update(Message::GalleryRefresh(GalleryKind::Home))
                .units()
                > 0
        );
        assert!(app.home.controller.generation() > prev_gen);
        assert!(app.home.controller.seed().is_none());
        assert!(app.home.controller.query_for_page(1).seed.is_none());
    }

    #[test]
    fn search_passes_raw_query_unchanged_applies_all_filters_and_validates_inputs() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        assert!(app.update(Message::Navigate(Route::Search)).units() > 0);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&["s1"], 1, 2, None)),
        );

        // Typing raw text does not submit until Enter/SearchSubmit.
        let raw_query = "  cat -\"red hair\" +night @bob id:9 type:png like:ab12  ";
        let gen_before = app.search.controller.generation();
        assert_eq!(
            app.update(Message::SearchQueryChanged(raw_query.to_string()))
                .units(),
            0
        );
        assert_eq!(app.search.controller.generation(), gen_before);

        assert!(app.update(Message::SearchSubmit).units() > 0);
        assert_eq!(
            app.search.controller.query_for_page(1).q.as_deref(),
            Some(raw_query)
        );
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&["s2"], 1, 2, None)),
        );

        // Apply every documented filter control.
        assert!(
            app.update(Message::SearchToggleCategory(Category::General))
                .units()
                > 0
        );
        assert!(
            app.update(Message::SearchTogglePurity(Purity::Sketchy))
                .units()
                > 0
        );
        assert!(
            app.update(Message::SearchTogglePurity(Purity::Nsfw))
                .units()
                > 0
        );
        assert!(
            app.update(Message::SearchSelectSorting(Sorting::Toplist))
                .units()
                > 0
        );
        assert!(
            app.update(Message::SearchSelectOrder(SortOrder::Asc))
                .units()
                > 0
        );
        assert!(
            app.update(Message::SearchSelectTopRange(TopRange::ThreeDays))
                .units()
                > 0
        );

        // Invalid filter text blocks submission and shows an error without touching the controller.
        let _ = app.update(Message::SearchAtleastChanged("bad-dim".into()));
        assert_eq!(app.update(Message::SearchSubmit).units(), 0);
        assert!(app.search_filter_error.is_some());
        let _ = app.view();

        let _ = app.update(Message::SearchAtleastChanged("1920x1080".into()));
        let _ = app.update(Message::SearchResolutionsChanged(
            "2560x1440, 3840x2160".into(),
        ));
        let _ = app.update(Message::SearchRatiosChanged("16x9, landscape".into()));
        let _ = app.update(Message::SearchColorsChanged("#3366AA".into()));
        assert!(app.update(Message::SearchSubmit).units() > 0);
        assert!(app.search_filter_error.is_none());

        let q = app.search.controller.query_for_page(1);
        assert_eq!(q.q.as_deref(), Some(raw_query));
        assert_eq!(
            q.categories,
            Some(CategoryMask {
                general: false,
                anime: true,
                people: true,
            })
        );
        assert_eq!(q.purity, Some(PurityMask::ALL));
        assert_eq!(q.sorting, Some(Sorting::Toplist));
        assert_eq!(q.order, Some(SortOrder::Asc));
        assert_eq!(q.top_range, Some(TopRange::ThreeDays));
        assert_eq!(q.atleast, None);
        assert_eq!(
            q.resolutions,
            vec![Dimensions::new(2560, 1440), Dimensions::new(3840, 2160)]
        );
        assert_eq!(
            q.ratios,
            vec![AspectRatio::new("16x9"), AspectRatio::new("landscape")]
        );
        assert_eq!(q.colors.as_deref(), Some("3366aa"));

        // Guest selecting NSFW and receiving 401 surfaces upstream's error without revocation.
        let guest_scope = app.session.scope();
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Err(ProviderError::Unauthorized),
        );
        assert_eq!(app.session.scope(), guest_scope);
        assert_eq!(
            *app.search.controller.status(),
            DiscoveryStatus::Failed {
                page: 1,
                error: ProviderError::Unauthorized,
            }
        );
        let _ = app.view();

        // Clear resets query & filters back to session defaults.
        assert!(app.update(Message::SearchClear).units() > 0);
        assert!(app.search_query_input.is_empty());
        assert!(app.search_atleast_input.is_empty());
        assert!(app.search_colors_input.is_empty());
        let reset_q = app.search.controller.query_for_page(1);
        assert!(reset_q.q.is_none());
        assert_eq!(reset_q.purity, Some(PurityMask::SFW_ONLY));
        assert_eq!(reset_q.categories, Some(CategoryMask::ALL));
        let _ = app.update(Message::SearchToggleFiltersPanel);
        assert!(app.search_filters_expanded);
        let _ = app.update(Message::SearchToggleFiltersPanel);
        assert!(!app.search_filters_expanded);
        let _ = app.view();
    }

    #[test]
    fn superseded_page_and_stale_thumbnail_responses_are_dropped() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        assert!(app.ensure_route_loaded(Route::Home).units() > 0);
        let gen1 = app.home.controller.generation();
        let handle1 = app.home.page_in_flight.as_ref().unwrap().handle.clone();

        // Switch feed before gen 1 finishes: handle1 is aborted and late gen 1 page is ignored.
        assert!(app.update(Message::HomeSelectToplist).units() > 0);
        assert!(handle1.is_aborted());
        let gen2 = app.home.controller.generation();
        assert!(gen2 > gen1);

        let _ = app.update(Message::DiscoveryPageLoaded {
            kind: GalleryKind::Home,
            response: Box::new(PageResponse {
                generation: gen1,
                scope: app.session.scope(),
                page: 1,
                result: Ok(sample_page(&["old1"], 1, 1, None)),
            }),
        });
        assert!(app.home.controller.items().is_empty());
        assert_eq!(*app.home.controller.status(), DiscoveryStatus::Loading);

        // Deliver gen 2 page 1; thumbnails start InFlight.
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["new1", "new2"], 1, 1, None)),
        );
        assert!(matches!(
            app.home.thumbnails.get(&WallpaperId::new("new1")),
            Some(ThumbnailEntry::InFlight { .. })
        ));

        // Stale generation and stale scope thumbnail completions are dropped.
        let attempt = in_flight_attempt(&mut app, GalleryKind::Home, &WallpaperId::new("new1"));
        let _ = app.update(Message::ThumbnailLoaded {
            kind: GalleryKind::Home,
            attempt,
            generation: gen1,
            scope: app.session.scope(),
            id: WallpaperId::new("new1"),
            result: Ok(sample_loaded_thumb(false)),
        });
        let _ = app.update(Message::ThumbnailLoaded {
            kind: GalleryKind::Home,
            attempt,
            generation: gen2,
            scope: SessionScope::guest(app.session.scope().generation + 99),
            id: WallpaperId::new("new1"),
            result: Ok(sample_loaded_thumb(false)),
        });
        assert!(matches!(
            app.home.thumbnails.get(&WallpaperId::new("new1")),
            Some(ThumbnailEntry::InFlight { .. })
        ));

        // Matching completion with stale = true lands and renders cleanly.
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Home,
            "new1",
            Ok(sample_loaded_thumb(true)),
        );
        assert!(matches!(
            app.home.thumbnails.get(&WallpaperId::new("new1")),
            Some(ThumbnailEntry::Loaded { stale: true, .. })
        ));
        let _ = app.view();
    }

    #[test]
    fn session_transitions_cancel_in_flight_work_and_clear_previous_textures() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        sign_in(&mut app, "alice");
        let alice_id = app.session.active_account().unwrap().id.clone();
        sign_in(&mut app, "bob");

        // Signing in on Route::Home already started Bob's Home load; deliver page 1 and
        // populate one loaded texture + one in-flight thumbnail, then switch to Search and
        // populate a loaded texture + an in-flight page 2 fetch.
        assert_eq!(*app.home.controller.status(), DiscoveryStatus::Loading);
        assert_eq!(app.home.page_in_flight.as_ref().map(|p| p.page), Some(1));
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["bob-h1", "bob-h2"], 1, 2, None)),
        );
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Home,
            "bob-h1",
            Ok(sample_loaded_thumb(false)),
        );
        let (home_cancel, home_thumb_handle) = match app
            .home
            .thumbnails
            .get(&WallpaperId::new("bob-h2"))
            .unwrap()
        {
            ThumbnailEntry::InFlight { cancel, handle, .. } => (cancel.clone(), handle.clone()),
            _ => panic!("bob-h2 should be in flight"),
        };

        assert!(app.update(Message::Navigate(Route::Search)).units() > 0);
        let _ = app.update(Message::SearchQueryChanged("secret".into()));
        assert!(app.update(Message::SearchSubmit).units() > 0);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&["bob-s1"], 1, 3, None)),
        );
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Search,
            "bob-s1",
            Ok(sample_loaded_thumb(false)),
        );
        let next_req = app.search.controller.request_next_page().unwrap();
        let _ = app.spawn_page_request(GalleryKind::Search, next_req);
        let search_page_handle = app.search.page_in_flight.as_ref().unwrap().handle.clone();

        // SwitchAccount clears both galleries, cancels/aborts in-flight work, and reloads Search.
        assert!(app.update(Message::SwitchAccount(alice_id)).units() > 0);
        assert!(home_cancel.is_cancelled());
        assert!(home_thumb_handle.is_aborted());
        assert!(search_page_handle.is_aborted());
        assert!(app.home.thumbnails.is_empty());
        assert!(app.search.thumbnails.is_empty());
        assert!(app.home.controller.items().is_empty());
        assert!(app.search_query_input.is_empty());
        assert_eq!(app.search.page_in_flight.as_ref().unwrap().page, 1);

        // Removing the local key mid-session clears the account's textures and reloads as Guest.
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&["alice-s1"], 1, 2, None)),
        );
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Search,
            "alice-s1",
            Ok(sample_loaded_thumb(false)),
        );
        let p2_req = app.search.controller.request_next_page().unwrap();
        let _ = app.spawn_page_request(GalleryKind::Search, p2_req);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            2,
            Err(ProviderError::MissingCredential),
        );
        assert_eq!(app.session.scope().kind, SessionKind::Guest);
        assert!(app.search.thumbnails.is_empty());
        assert!(app.home.thumbnails.is_empty());
        assert_eq!(
            app.search.page_in_flight.as_ref().map(|p| &p.scope.kind),
            Some(&SessionKind::Guest)
        );
        assert_eq!(app.search.controller.filters().purity, PurityMask::SFW_ONLY);

        // Sign-in from Guest and Sign-out both clear textures and reset active route.
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&["guest-s1"], 1, 1, None)),
        );
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Search,
            "guest-s1",
            Ok(sample_loaded_thumb(false)),
        );
        sign_in(&mut app, "carol");
        assert!(app.search.thumbnails.is_empty());
        assert_eq!(
            app.search.page_in_flight.as_ref().map(|p| &p.scope),
            Some(&app.session.scope())
        );

        let carol_page_handle = app.search.page_in_flight.as_ref().unwrap().handle.clone();
        let _ = app.update(Message::SwitchToGuest);
        assert!(carol_page_handle.is_aborted());
        assert_eq!(app.session.scope().kind, SessionKind::Guest);
    }

    #[test]
    fn scroll_away_cancels_out_of_viewport_thumbnail_loads() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        assert!(app.ensure_route_loaded(Route::Home).units() > 0);
        let ids: Vec<String> = (0..40).map(|i| format!("w{i:02}")).collect();
        let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&id_refs, 1, 1, None)),
        );

        // At scroll_y = 0 (viewport 1200x580 -> 4 cols, visible rows 0..=4 => 0..20), w00 is in
        // flight and w39 is not requested yet.
        let (w00_cancel, w00_handle) = match app.home.thumbnails.get(&WallpaperId::new("w00")) {
            Some(ThumbnailEntry::InFlight { cancel, handle, .. }) => {
                (cancel.clone(), handle.clone())
            }
            _ => panic!("w00 should start in flight"),
        };
        assert!(!w00_cancel.is_cancelled());
        assert!(!w00_handle.is_aborted());
        assert!(!app.home.thumbnails.contains_key(&WallpaperId::new("w39")));

        // Scroll to the bottom rows so row 0 leaves the visible + overscan window and w39 enters.
        let content_h = app.home.metrics.total_content_height(40);
        let bottom_offset = (content_h - 450.0).max(0.0);
        let _ = app.update(Message::GalleryScrolled {
            kind: GalleryKind::Home,
            offset_y: bottom_offset,
            viewport_width: 1200.0,
            viewport_height: 450.0,
            content_height: content_h,
        });

        assert!(w00_cancel.is_cancelled());
        assert!(w00_handle.is_aborted());
        assert!(!app.home.thumbnails.contains_key(&WallpaperId::new("w00")));
        assert!(matches!(
            app.home.thumbnails.get(&WallpaperId::new("w39")),
            Some(ThumbnailEntry::InFlight { .. })
        ));
    }

    #[test]
    fn infinite_scroll_deduplicates_and_stops_at_last_page() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        assert!(app.ensure_route_loaded(Route::Home).units() > 0);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["p1a", "p1b", "p1c", "p1d"], 1, 2, None)),
        );

        let content_h = app.home.metrics.total_content_height(4);
        assert!(
            app.update(Message::GalleryScrolled {
                kind: GalleryKind::Home,
                offset_y: 200.0,
                viewport_width: 1200.0,
                viewport_height: 580.0,
                content_height: content_h,
            })
            .units()
                > 0
        );
        assert_eq!(app.home.page_in_flight.as_ref().map(|p| p.page), Some(2));
        let p2_handle = app.home.page_in_flight.as_ref().unwrap().handle.clone();

        // Scrolling again while page 2 is in flight does not start a duplicate fetch.
        assert_eq!(
            app.update(Message::GalleryScrolled {
                kind: GalleryKind::Home,
                offset_y: 210.0,
                viewport_width: 1200.0,
                viewport_height: 580.0,
                content_height: content_h,
            })
            .units(),
            0
        );
        assert!(!p2_handle.is_aborted());
        assert_eq!(app.home.page_in_flight.as_ref().map(|p| p.page), Some(2));

        // Deliver page 2 (last_page = 2); scrolling near bottom no longer starts page 3.
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            2,
            Ok(sample_page(&["p2a", "p2b"], 2, 2, None)),
        );
        assert!(!app.home.controller.can_load_more());
        let content_h = app.home.metrics.total_content_height(6);
        let _ = app.update(Message::GalleryScrolled {
            kind: GalleryKind::Home,
            offset_y: 300.0,
            viewport_width: 1200.0,
            viewport_height: 580.0,
            content_height: content_h,
        });
        assert!(app.home.page_in_flight.is_none());
    }

    #[test]
    fn discovery_error_and_retry_recover_pages_and_failed_thumbnails() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        assert!(app.ensure_route_loaded(Route::Home).units() > 0);
        let _ = deliver_page(&mut app, GalleryKind::Home, 1, Err(ProviderError::Network));
        assert_eq!(
            *app.home.controller.status(),
            DiscoveryStatus::Failed {
                page: 1,
                error: ProviderError::Network,
            }
        );
        let _ = app.view();

        assert!(app.update(Message::GalleryRetry(GalleryKind::Home)).units() > 0);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["a", "b"], 1, 2, None)),
        );
        assert_eq!(*app.home.controller.status(), DiscoveryStatus::Ready);

        // Page 2 error leaves page 1 visible and blocks further scroll hammer until Retry.
        let req2 = app.home.controller.request_next_page().unwrap();
        let _ = app.spawn_page_request(GalleryKind::Home, req2);
        let _ = deliver_page(&mut app, GalleryKind::Home, 2, Err(ProviderError::Timeout));
        assert_eq!(app.home.controller.items().len(), 2);
        let _ = app.update(Message::GalleryScrolled {
            kind: GalleryKind::Home,
            offset_y: 200.0,
            viewport_width: 1200.0,
            viewport_height: 580.0,
            content_height: 400.0,
        });
        assert!(app.home.page_in_flight.is_none());

        assert!(app.update(Message::GalleryRetry(GalleryKind::Home)).units() > 0);
        assert_eq!(app.home.page_in_flight.as_ref().map(|p| p.page), Some(2));
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            2,
            Ok(sample_page(&["c"], 2, 2, None)),
        );
        assert_eq!(app.home.controller.items().len(), 3);

        // Failed thumbnail transitions to Failed and RetryThumbnail re-queues it.
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Home,
            "a",
            Err(ImagePipelineError::Provider(ProviderError::Timeout)),
        );
        assert!(matches!(
            app.home.thumbnails.get(&WallpaperId::new("a")),
            Some(ThumbnailEntry::Failed { .. })
        ));
        let _ = app.view();
        assert!(
            app.update(Message::RetryThumbnail {
                kind: GalleryKind::Home,
                id: WallpaperId::new("a"),
            })
            .units()
                > 0
        );
        assert!(matches!(
            app.home.thumbnails.get(&WallpaperId::new("a")),
            Some(ThumbnailEntry::InFlight { .. })
        ));
    }

    #[test]
    fn keyboard_grid_navigation_moves_selection_and_respects_search_input_focus() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        assert!(app.ensure_route_loaded(Route::Home).units() > 0);
        let ids: Vec<String> = (0..20).map(|i| format!("k{i:02}")).collect();
        let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&id_refs, 1, 1, None)),
        );

        // Navigating via GalleryFocusChecked only moves selection when the gallery owns focus.
        let _ = app.update(Message::GalleryFocusChecked {
            kind: GalleryKind::Home,
            key: GridKey::Down,
            gallery_focused: false,
        });
        assert_eq!(app.home.selected, None);

        let _ = app.update(Message::GalleryFocusChecked {
            kind: GalleryKind::Home,
            key: GridKey::Down,
            gallery_focused: true,
        });
        assert_eq!(app.home.selected, Some(0));
        let _ = app.update(Message::GalleryFocusChecked {
            kind: GalleryKind::Home,
            key: GridKey::Right,
            gallery_focused: true,
        });
        assert_eq!(app.home.selected, Some(1));
        let cols = app.home.metrics.columns();
        assert!(cols >= 2);
        let _ = app.update(Message::GalleryFocusChecked {
            kind: GalleryKind::Home,
            key: GridKey::Down,
            gallery_focused: true,
        });
        assert_eq!(app.home.selected, Some(1 + cols));
        let _ = app.update(Message::GalleryFocusChecked {
            kind: GalleryKind::Home,
            key: GridKey::Left,
            gallery_focused: true,
        });
        assert_eq!(app.home.selected, Some(cols));
        let _ = app.update(Message::GalleryFocusChecked {
            kind: GalleryKind::Home,
            key: GridKey::Up,
            gallery_focused: true,
        });
        assert_eq!(app.home.selected, Some(0));
        let _ = app.update(Message::GalleryFocusChecked {
            kind: GalleryKind::Home,
            key: GridKey::PageDown,
            gallery_focused: true,
        });
        assert!(app.home.selected.unwrap() > 0);
        let _ = app.update(Message::GalleryFocusChecked {
            kind: GalleryKind::Home,
            key: GridKey::PageUp,
            gallery_focused: true,
        });
        assert_eq!(app.home.selected, Some(0));
        let _ = app.update(Message::GalleryFocusChecked {
            kind: GalleryKind::Home,
            key: GridKey::End,
            gallery_focused: true,
        });
        assert_eq!(app.home.selected, Some(19));
        assert!(app.home.metrics.scroll_y > 0.0);
        let _ = app.update(Message::GalleryFocusChecked {
            kind: GalleryKind::Home,
            key: GridKey::Home,
            gallery_focused: true,
        });
        assert_eq!(app.home.selected, Some(0));
        assert_eq!(app.home.metrics.scroll_y, 0.0);

        // On Search, RuntimeGalleryKey queries input focus first; focused inputs suppress grid nav.
        assert!(app.update(Message::Navigate(Route::Search)).units() > 0);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&["s0", "s1"], 1, 1, None)),
        );
        assert!(
            app.update(Message::RuntimeGalleryKey(GridKey::Down))
                .units()
                > 0
        );
        assert_eq!(app.search.selected, None);

        assert_eq!(
            app.update(Message::GalleryFocusChecked {
                kind: GalleryKind::Search,
                key: GridKey::Down,
                gallery_focused: false,
            })
            .units(),
            0
        );
        assert_eq!(app.search.selected, None);

        let _ = app.update(Message::GalleryFocusChecked {
            kind: GalleryKind::Search,
            key: GridKey::Down,
            gallery_focused: true,
        });
        assert_eq!(app.search.selected, Some(0));
    }

    #[test]
    fn unsupported_feature_handoffs_open_exact_wallhaven_urls_and_report_errors() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        static LAUNCHED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        LAUNCHED.lock().unwrap().clear();
        app.launch_browser = |url| {
            wallora_windows::validate_wallhaven_handoff_url(url)?;
            LAUNCHED.lock().unwrap().push(url.to_string());
            Ok(())
        };

        let _ = app.update(Message::OpenUnsupportedFeature(
            UnsupportedFeature::HotSorting,
        ));
        let _ = app.update(Message::OpenUnsupportedFeature(
            UnsupportedFeature::AiArtFilter,
        ));
        assert_eq!(
            *LAUNCHED.lock().unwrap(),
            vec![
                "https://wallhaven.cc/hot".to_string(),
                "https://wallhaven.cc/search".to_string(),
            ]
        );

        app.launch_browser = |_| Err("browser launch blocked".into());
        let _ = app.update(Message::OpenUnsupportedFeature(
            UnsupportedFeature::HotSorting,
        ));
        assert!(
            app.session
                .notice()
                .unwrap()
                .message
                .contains("browser launch blocked")
        );
    }

    #[test]
    fn home_site_gap_handoffs_open_expected_urls_and_report_launch_errors() {
        use wallora_core::services::SiteGapAction;

        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        static SITE_GAP_LAUNCHES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        SITE_GAP_LAUNCHES.lock().unwrap().clear();
        app.launch_browser = |url| {
            wallora_windows::validate_wallhaven_handoff_url(url)?;
            SITE_GAP_LAUNCHES.lock().unwrap().push(url.to_string());
            Ok(())
        };

        assert_eq!(app.route, Route::Home);
        assert!(!app.home_site_gaps_expanded);
        let initial_generation = app.home.controller.generation();
        let initial_view = app.home.controller.view();
        let _ = app.view();

        assert_eq!(app.update(Message::HomeToggleSiteGaps).units(), 0);
        assert!(app.home_site_gaps_expanded);
        assert_eq!(app.home.controller.generation(), initial_generation);
        assert_eq!(app.home.controller.view(), initial_view);
        let _ = app.view();

        for action in SiteGapAction::ALL {
            assert_eq!(app.update(Message::OpenSiteGap(action)).units(), 0);
        }
        assert_eq!(
            app.update(Message::OpenUnsupportedFeature(
                UnsupportedFeature::HotSorting,
            ))
            .units(),
            0
        );
        assert_eq!(
            *SITE_GAP_LAUNCHES.lock().unwrap(),
            vec![
                "https://wallhaven.cc/".to_string(),
                "https://wallhaven.cc/tags".to_string(),
                "https://wallhaven.cc/untagged".to_string(),
                "https://wallhaven.cc/upload".to_string(),
                "https://wallhaven.cc/forums".to_string(),
                "https://wallhaven.cc/hot".to_string(),
            ]
        );

        assert_eq!(app.update(Message::HomeToggleSiteGaps).units(), 0);
        assert!(!app.home_site_gaps_expanded);
        let _ = app.view();

        app.launch_browser = |_| Err("site gap browser blocked".into());
        for action in [SiteGapAction::UploadWallpaper, SiteGapAction::Forums] {
            app.session.set_notice(None);
            let _ = app.update(Message::OpenSiteGap(action));
            let notice = app
                .session
                .notice()
                .expect("launch error should surface as session notice");
            assert_eq!(notice.level, NoticeLevel::Warning);
            assert!(
                notice
                    .message
                    .contains("Could not open wallhaven.cc in browser:")
            );
            assert!(notice.message.contains("site gap browser blocked"));
            assert_eq!(app.route, Route::Home);
        }
    }

    #[test]
    fn thumbnail_loader_uses_cache_pipeline_when_open_and_uncached_fallback_otherwise() {
        let paths = TestPaths::new();
        let host = CacheHost::new().expect("cache runtime");
        let app = test_app_with_cache(&paths, &host);
        assert!(matches!(app.thumbnail_loader, ThumbnailLoader::Cached(_)));

        let url_str = "https://th.wallhaven.cc/lg/ab/cached-thumb.png";
        let scope = app.session.scope();
        let cache = app.cache.clone().unwrap();
        let png_bytes = {
            fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
                out.extend_from_slice(&(data.len() as u32).to_be_bytes());
                out.extend_from_slice(kind);
                out.extend_from_slice(data);
                let mut crc_input = Vec::with_capacity(4 + data.len());
                crc_input.extend_from_slice(kind);
                crc_input.extend_from_slice(data);
                out.extend_from_slice(&crc32_ieee(&crc_input).to_be_bytes());
            }

            let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
            push_chunk(&mut out, b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0]);
            let raw = [0u8, 10, 20, 30, 255];
            let mut s1 = 1u32;
            let mut s2 = 0u32;
            for &b in &raw {
                s1 = (s1 + u32::from(b)) % 65521;
                s2 = (s2 + s1) % 65521;
            }
            let adler = (s2 << 16) | s1;
            let mut idat = vec![0x78, 0x01, 0x01, 0x05, 0x00, 0xFA, 0xFF];
            idat.extend_from_slice(&raw);
            idat.extend_from_slice(&adler.to_be_bytes());
            push_chunk(&mut out, b"IDAT", &idat);
            push_chunk(&mut out, b"IEND", &[]);
            out
        };
        let key = CacheKey::new(ImageClass::Thumbnail, url_str).unwrap();
        let loader = app.thumbnail_loader.clone();
        let (loaded, cancelled_err) = host
            .block_on(async move {
                cache
                    .put(key, scope.clone(), Some(png_bytes.len() as u64), png_bytes)
                    .await
                    .unwrap();
                cache
                    .set_connectivity(CacheConnectivity::Offline)
                    .await
                    .unwrap();
                let loaded = loader
                    .load(
                        ImageRequest::thumbnail_url(url_str, scope.clone()).unwrap(),
                        CancelToken::new(),
                    )
                    .await
                    .expect("offline cache hit decodes");
                let token = CancelToken::new();
                token.cancel();
                let err = loader
                    .load(ImageRequest::thumbnail_url(url_str, scope).unwrap(), token)
                    .await
                    .unwrap_err();
                (loaded, err)
            })
            .expect("cache host task");
        assert!(loaded.stale);
        assert_eq!(cancelled_err, ImagePipelineError::Cancelled);

        drop(app);
        host.shutdown();

        let uncached_paths = TestPaths::new();
        let uncached_app = test_app(&uncached_paths);
        assert!(matches!(
            uncached_app.thumbnail_loader,
            ThumbnailLoader::Uncached { .. }
        ));
        let uncached_loader = uncached_app.thumbnail_loader.clone();
        let scope = uncached_app.session.scope();
        let second_host = CacheHost::new().expect("second runtime");
        let err = second_host
            .block_on(async move {
                let token = CancelToken::new();
                token.cancel();
                uncached_loader
                    .load(ImageRequest::thumbnail_url(url_str, scope).unwrap(), token)
                    .await
                    .unwrap_err()
            })
            .expect("uncached cancel task");
        assert_eq!(err, ImagePipelineError::Cancelled);
        second_host.shutdown();
    }

    fn sample_detail_wallpaper(id: &str, purity: Purity) -> Wallpaper {
        let mut wp = sample_wallpaper(id, purity);
        wp.short_url = Some(format!("https://whvn.cc/{id}"));
        wp.uploader = Some(wallora_core::domain::Uploader {
            username: "artist_one".to_string(),
            group: "Moderator".to_string(),
            avatar: None,
        });
        wp.source = "https://example.invalid/art".to_string();
        wp.colors = vec!["#1e1c1a".to_string(), "#f37316".to_string()];
        wp.file_size = 524_288;
        wp.file_type = "image/png".to_string();
        wp.path = format!("https://w.wallhaven.cc/full/ab/wallhaven-{id}.png");
        wp.tags = vec![wallora_core::domain::Tag {
            id: 42,
            name: "landscape".to_string(),
            alias: String::new(),
            category_id: 2,
            category: "Nature".to_string(),
            purity: Purity::Sfw,
            created_at: "2020-01-01 00:00:00".to_string(),
        }];
        wp
    }

    #[test]
    fn detail_opens_via_click_and_enter_and_back_preserves_gallery_state() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        assert!(app.ensure_route_loaded(Route::Home).units() > 0);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["d1", "d2"], 1, 2, None)),
        );
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Home,
            "d1",
            Ok(sample_loaded_thumb(false)),
        );
        app.home.metrics.scroll_y = 240.0;

        // Pressing Enter with no selection does nothing.
        assert_eq!(
            app.update(Message::GalleryFocusChecked {
                kind: GalleryKind::Home,
                key: GridKey::Activate,
                gallery_focused: true,
            })
            .units(),
            0
        );
        assert_eq!(app.route, Route::Home);

        // Clicking tile 1 opens Detail and retains return_to = Home.
        assert!(
            app.update(Message::GallerySelectTile {
                kind: GalleryKind::Home,
                index: 1,
            })
            .units()
                > 0
        );
        assert_eq!(app.route, Route::Detail(WallpaperId::new("d2")));
        assert_eq!(app.home.selected, Some(1));
        assert!(app.detail.is_some());

        // Back restores Home with items, scroll offset, selected index, and cached thumbnail intact.
        let back_task = app.update(Message::DetailBack);
        assert!(back_task.units() > 0);
        assert_eq!(app.route, Route::Home);
        assert!(app.detail.is_none());
        assert_eq!(app.home.controller.items().len(), 2);
        assert_eq!(app.home.metrics.scroll_y, 240.0);
        assert_eq!(app.home.selected, Some(1));
        assert!(matches!(
            app.home.thumbnails.get(&WallpaperId::new("d1")),
            Some(ThumbnailEntry::Loaded { .. })
        ));

        // Search gallery: focused input suppresses Enter; unfocused Enter opens Detail for selected tile.
        assert!(app.update(Message::Navigate(Route::Search)).units() > 0);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&["s1", "s2"], 1, 1, None)),
        );
        app.search.selected = Some(0);
        assert_eq!(
            app.update(Message::GalleryFocusChecked {
                kind: GalleryKind::Search,
                key: GridKey::Activate,
                gallery_focused: false,
            })
            .units(),
            0
        );
        assert_eq!(app.route, Route::Search);

        assert!(
            app.update(Message::GalleryFocusChecked {
                kind: GalleryKind::Search,
                key: GridKey::Activate,
                gallery_focused: true,
            })
            .units()
                > 0
        );
        assert_eq!(app.route, Route::Detail(WallpaperId::new("s1")));
        let _ = app.update(Message::DetailBack);
        assert_eq!(app.route, Route::Search);
    }

    #[test]
    fn detail_metadata_stale_dropping_guest_401_and_preview_fallback_work() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        assert!(app.ensure_route_loaded(Route::Home).units() > 0);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["m1"], 1, 1, None)),
        );

        assert!(
            app.update(Message::GallerySelectTile {
                kind: GalleryKind::Home,
                index: 0,
            })
            .units()
                > 0
        );
        let op_id = match &app.detail.as_ref().unwrap().metadata {
            DetailMetadataState::Loading { op_id, .. } => *op_id,
            _ => panic!("expected loading metadata"),
        };
        let scope = app.session.scope();
        let full = sample_detail_wallpaper("m1", Purity::Sfw);

        // Stale op_id and stale scope are dropped cleanly.
        let _ = app.update(Message::DetailMetadataLoaded {
            op_id: op_id + 99,
            scope: scope.clone(),
            id: WallpaperId::new("m1"),
            result: Box::new(Ok(full.clone())),
        });
        assert!(matches!(
            app.detail.as_ref().unwrap().metadata,
            DetailMetadataState::Loading { .. }
        ));
        let _ = app.update(Message::DetailMetadataLoaded {
            op_id,
            scope: SessionScope::guest(scope.generation + 5),
            id: WallpaperId::new("m1"),
            result: Box::new(Ok(full.clone())),
        });
        assert!(matches!(
            app.detail.as_ref().unwrap().metadata,
            DetailMetadataState::Loading { .. }
        ));

        // Delivering valid full metadata starts preview loading and renders cleanly.
        assert!(
            app.update(Message::DetailMetadataLoaded {
                op_id,
                scope: scope.clone(),
                id: WallpaperId::new("m1"),
                result: Box::new(Ok(full.clone())),
            })
            .units()
                > 0
        );
        assert!(app.detail.as_ref().unwrap().full_wallpaper().is_some());
        let (preview_op, fallback_used) = match &app.detail.as_ref().unwrap().preview {
            DetailPreviewState::Loading {
                op_id,
                fallback_used,
                ..
            } => (*op_id, *fallback_used),
            _ => panic!("expected preview loading"),
        };
        assert!(!fallback_used);
        let _ = app.view();

        // Reactive preview budget error falls back to thumbnail preview.
        assert!(
            app.update(Message::DetailPreviewLoaded {
                op_id: preview_op,
                scope: scope.clone(),
                id: WallpaperId::new("m1"),
                fallback_used: false,
                result: Err(ImagePipelineError::Provider(ProviderError::ImageTooLarge {
                    limit: PREVIEW_BYTE_LIMIT,
                })),
            })
            .units()
                > 0
        );
        let fallback_op = match &app.detail.as_ref().unwrap().preview {
            DetailPreviewState::Loading {
                op_id,
                fallback_used: true,
                ..
            } => *op_id,
            _ => panic!("expected fallback preview loading"),
        };
        let _ = app.update(Message::DetailPreviewLoaded {
            op_id: fallback_op,
            scope: scope.clone(),
            id: WallpaperId::new("m1"),
            fallback_used: true,
            result: Ok(sample_loaded_thumb(false)),
        });
        assert!(matches!(
            app.detail.as_ref().unwrap().preview,
            DetailPreviewState::Loaded {
                fallback_used: true,
                ..
            }
        ));
        let _ = app.view();

        // Proactive preview budget check uses fallback immediately when file_size > 64 MB.
        let mut oversized = full;
        oversized.file_size = (PREVIEW_BYTE_LIMIT as u64) + 1;
        let _ = app.update(Message::DetailRetryMetadata);
        let retry_op = match &app.detail.as_ref().unwrap().metadata {
            DetailMetadataState::Loading { op_id, .. } => *op_id,
            _ => panic!("expected loading metadata on retry"),
        };
        let _ = app.update(Message::DetailMetadataLoaded {
            op_id: retry_op,
            scope: scope.clone(),
            id: WallpaperId::new("m1"),
            result: Box::new(Ok(oversized)),
        });
        assert!(matches!(
            app.detail.as_ref().unwrap().preview,
            DetailPreviewState::Loading {
                fallback_used: true,
                ..
            }
        ));

        // Guest 401 surfaces upstream's error without revoking Guest session.
        let _ = app.update(Message::DetailRetryMetadata);
        let nsfw_op = match &app.detail.as_ref().unwrap().metadata {
            DetailMetadataState::Loading { op_id, .. } => *op_id,
            _ => panic!("expected loading metadata"),
        };
        let _ = app.update(Message::DetailMetadataLoaded {
            op_id: nsfw_op,
            scope: scope.clone(),
            id: WallpaperId::new("m1"),
            result: Box::new(Err(ProviderError::Unauthorized)),
        });
        assert_eq!(app.session.scope(), scope);
        assert!(matches!(
            app.detail.as_ref().unwrap().metadata,
            DetailMetadataState::Failed {
                error: ProviderError::Unauthorized,
                ..
            }
        ));
        let _ = app.view();
    }

    #[test]
    fn detail_scope_transitions_and_401_revocation_clear_state_and_cancel_tasks() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        sign_in(&mut app, "alice");
        assert_eq!(*app.home.controller.status(), DiscoveryStatus::Loading);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["a1"], 1, 1, None)),
        );

        let _ = app.update(Message::GallerySelectTile {
            kind: GalleryKind::Home,
            index: 0,
        });
        let scope = app.session.scope();
        let meta_op = match &app.detail.as_ref().unwrap().metadata {
            DetailMetadataState::Loading { op_id, .. } => *op_id,
            _ => panic!("expected metadata loading"),
        };
        let _ = app.update(Message::DetailMetadataLoaded {
            op_id: meta_op,
            scope: scope.clone(),
            id: WallpaperId::new("a1"),
            result: Box::new(Ok(sample_detail_wallpaper("a1", Purity::Sfw))),
        });
        let preview_cancel = match &app.detail.as_ref().unwrap().preview {
            DetailPreviewState::Loading { cancel, .. } => cancel.clone(),
            _ => panic!("expected preview loading"),
        };

        // SignOut cancels preview task, drops Detail state/texture, and exits Detail route.
        let _ = app.update(Message::SignOut);
        assert!(preview_cancel.is_cancelled());
        assert!(app.detail.is_none());
        assert_eq!(app.route, Route::Home);
        assert_eq!(app.session.scope().kind, SessionKind::Guest);

        // Account 401 revocation during Detail metadata load clears Detail and bumps generation.
        sign_in(&mut app, "bob");
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["b1"], 1, 1, None)),
        );
        let _ = app.update(Message::GallerySelectTile {
            kind: GalleryKind::Home,
            index: 0,
        });
        let bob_scope = app.session.scope();
        let bob_op = match &app.detail.as_ref().unwrap().metadata {
            DetailMetadataState::Loading { op_id, .. } => *op_id,
            _ => panic!("expected metadata loading"),
        };
        let _ = app.update(Message::DetailMetadataLoaded {
            op_id: bob_op,
            scope: bob_scope.clone(),
            id: WallpaperId::new("b1"),
            result: Box::new(Err(ProviderError::Unauthorized)),
        });
        assert_eq!(app.session.scope().kind, SessionKind::Guest);
        assert!(app.session.scope().generation > bob_scope.generation);
        assert!(app.detail.is_none());
        assert_eq!(app.route, Route::Home);
    }

    #[test]
    fn detail_tag_like_copy_handoff_and_download_lifecycle_work() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        static DETAIL_LAUNCHES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        DETAIL_LAUNCHES.lock().unwrap().clear();
        app.launch_browser = |url| {
            wallora_windows::validate_wallhaven_handoff_url(url)?;
            DETAIL_LAUNCHES.lock().unwrap().push(url.to_string());
            Ok(())
        };

        assert!(app.ensure_route_loaded(Route::Home).units() > 0);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["z9k2"], 1, 1, None)),
        );
        let _ = app.update(Message::GallerySelectTile {
            kind: GalleryKind::Home,
            index: 0,
        });
        let scope = app.session.scope();
        let meta_op = match &app.detail.as_ref().unwrap().metadata {
            DetailMetadataState::Loading { op_id, .. } => *op_id,
            _ => panic!("expected metadata loading"),
        };
        let wp = sample_detail_wallpaper("z9k2", Purity::Sfw);
        let _ = app.update(Message::DetailMetadataLoaded {
            op_id: meta_op,
            scope: scope.clone(),
            id: WallpaperId::new("z9k2"),
            result: Box::new(Ok(wp.clone())),
        });

        // Copy links (page, original, short) emit clipboard tasks and confirmation text.
        for (target, url, expected_text) in [
            (
                DetailCopyTarget::Page,
                wp.url.clone(),
                "Copied page URL to clipboard.",
            ),
            (
                DetailCopyTarget::Original,
                wp.path.clone(),
                "Copied original image URL to clipboard.",
            ),
            (
                DetailCopyTarget::Short,
                wp.short_url.clone().unwrap(),
                "Copied short URL to clipboard.",
            ),
        ] {
            let task = app.update(Message::DetailCopyLink { target, url });
            assert!(task.units() > 0);
            assert_eq!(
                app.detail.as_ref().unwrap().copy_feedback.as_deref(),
                Some(expected_text)
            );
        }

        // Crop & Scale and image-similar hand-offs open https://wallhaven.cc/w/z9k2.
        for action in DetailUnsupportedAction::ALL {
            assert_eq!(action.label(), "Open on wallhaven.cc");
            let _ = app.update(Message::DetailOpenHandOff(action));
        }
        assert_eq!(
            *DETAIL_LAUNCHES.lock().unwrap(),
            vec![
                "https://wallhaven.cc/w/z9k2".to_string(),
                "https://wallhaven.cc/w/z9k2".to_string(),
            ]
        );

        // Download flow: pick cancelled -> Idle; pick accepted -> progress -> saved (incl. collision note).
        assert!(app.update(Message::DetailDownloadOriginal).units() > 0);
        let pick_op = match &app.detail.as_ref().unwrap().download {
            DetailDownloadState::PickingLocation { op_id, .. } => *op_id,
            _ => panic!("expected PickingLocation"),
        };
        let _ = app.update(Message::DetailSavePathPicked {
            op_id: pick_op,
            scope: scope.clone(),
            id: WallpaperId::new("z9k2"),
            path: None,
        });
        assert!(matches!(
            app.detail.as_ref().unwrap().download,
            DetailDownloadState::Idle
        ));

        assert!(app.update(Message::DetailDownloadOriginal).units() > 0);
        let pick_op2 = match &app.detail.as_ref().unwrap().download {
            DetailDownloadState::PickingLocation { op_id, .. } => *op_id,
            _ => panic!("expected PickingLocation"),
        };
        let chosen = paths.0.local_dir.join("wallhaven-z9k2.png");
        assert!(
            app.update(Message::DetailSavePathPicked {
                op_id: pick_op2,
                scope: scope.clone(),
                id: WallpaperId::new("z9k2"),
                path: Some(chosen.clone()),
            })
            .units()
                > 0
        );
        let dl_op = match &app.detail.as_ref().unwrap().download {
            DetailDownloadState::Downloading { op_id, .. } => *op_id,
            _ => panic!("expected Downloading"),
        };
        assert_eq!(app.update(Message::FocusSearchShortcut).units(), 0);
        assert_eq!(
            app.update(Message::EscapePressed { captured: true })
                .units(),
            0
        );
        assert_eq!(app.route, Route::Detail(WallpaperId::new("z9k2")));
        let _ = app.update(Message::DetailDownloadProgress {
            op_id: dl_op,
            scope: scope.clone(),
            id: WallpaperId::new("z9k2"),
            bytes_written: 1024,
            total_bytes: Some(524_288),
        });
        let _ = app.view();

        let renamed = paths.0.local_dir.join("wallhaven-z9k2 (1).png");
        let _ = app.update(Message::DetailDownloadFinished {
            op_id: dl_op,
            scope: scope.clone(),
            id: WallpaperId::new("z9k2"),
            result: Ok(DownloadOutcome {
                path: renamed.clone(),
                bytes_written: 524_288,
                dimensions: (1920, 1080),
                collision_renamed: true,
            }),
        });
        assert!(matches!(
            &app.detail.as_ref().unwrap().download,
            DetailDownloadState::Saved {
                path,
                collision_renamed: true,
                ..
            } if *path == renamed
        ));
        let _ = app.view();

        // Download failure keeps actionable message and partial path visible, and Cancel resets to Idle.
        assert!(app.update(Message::DetailDownloadOriginal).units() > 0);
        let pick_op3 = match &app.detail.as_ref().unwrap().download {
            DetailDownloadState::PickingLocation { op_id, .. } => *op_id,
            _ => panic!("expected PickingLocation"),
        };
        let _ = app.update(Message::DetailSavePathPicked {
            op_id: pick_op3,
            scope: scope.clone(),
            id: WallpaperId::new("z9k2"),
            path: Some(chosen.clone()),
        });
        let dl_op3 = match &app.detail.as_ref().unwrap().download {
            DetailDownloadState::Downloading { op_id, .. } => *op_id,
            _ => panic!("expected Downloading"),
        };
        let dl_cancel = match &app.detail.as_ref().unwrap().download {
            DetailDownloadState::Downloading { cancel, .. } => cancel.clone(),
            _ => panic!("expected cancel token"),
        };
        let _ = app.update(Message::DetailCancelDownload);
        assert!(dl_cancel.is_cancelled());
        assert!(matches!(
            app.detail.as_ref().unwrap().download,
            DetailDownloadState::Idle
        ));
        // Stale completion after cancel is dropped cleanly.
        let _ = app.update(Message::DetailDownloadFinished {
            op_id: dl_op3,
            scope: scope.clone(),
            id: WallpaperId::new("z9k2"),
            result: Err(DownloadError::DiskFull {
                detail: "disk full".to_string(),
                part_path: Some(paths.0.local_dir.join(".z9k2.part")),
            }),
        });
        assert!(matches!(
            app.detail.as_ref().unwrap().download,
            DetailDownloadState::Idle
        ));

        // Active download failure renders error and .part path cleanly.
        let _ = app.update(Message::DetailDownloadOriginal);
        let pick_op4 = match &app.detail.as_ref().unwrap().download {
            DetailDownloadState::PickingLocation { op_id, .. } => *op_id,
            _ => panic!("expected PickingLocation"),
        };
        let _ = app.update(Message::DetailSavePathPicked {
            op_id: pick_op4,
            scope: scope.clone(),
            id: WallpaperId::new("z9k2"),
            path: Some(chosen),
        });
        let dl_op4 = match &app.detail.as_ref().unwrap().download {
            DetailDownloadState::Downloading { op_id, .. } => *op_id,
            _ => panic!("expected Downloading"),
        };
        let part_file = paths.0.local_dir.join(".wallhaven-z9k2.png.abc.part");
        let _ = app.update(Message::DetailDownloadFinished {
            op_id: dl_op4,
            scope,
            id: WallpaperId::new("z9k2"),
            result: Err(DownloadError::DiskFull {
                detail: "disk full".to_string(),
                part_path: Some(part_file.clone()),
            }),
        });
        assert!(matches!(
            &app.detail.as_ref().unwrap().download,
            DetailDownloadState::Failed {
                part_path: Some(p),
                ..
            } if *p == part_file
        ));
        let _ = app.view();

        // Tag click opens Route::Tag(42), and "Search this tag" navigates to Search with id:42.
        assert!(
            app.update(Message::DetailSelectTag {
                id: 42,
                name: "landscape".to_string(),
            })
            .units()
                > 0
        );
        assert_eq!(app.route, Route::Tag(42));
        assert!(app.detail.is_none());
        assert_eq!(app.tag.controller.tag_id(), Some(42));
        assert!(app.update(Message::TagSearchThisTag).units() > 0);
        assert_eq!(app.route, Route::Search);
        assert_eq!(app.search_query_input, "id:42");
        assert_eq!(
            app.search.controller.query_for_page(1).q.as_deref(),
            Some("id:42")
        );

        // Open Detail from Search and click More like this -> navigates to Search with like:{id}.
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&["z9k2"], 1, 1, None)),
        );
        let _ = app.update(Message::GallerySelectTile {
            kind: GalleryKind::Search,
            index: 0,
        });
        assert_eq!(app.route, Route::Detail(WallpaperId::new("z9k2")));
        assert!(
            app.update(Message::DetailMoreLikeThis(WallpaperId::new("z9k2")))
                .units()
                > 0
        );
        assert_eq!(app.route, Route::Search);
        assert!(app.detail.is_none());
        assert_eq!(app.search_query_input, "like:z9k2");
        assert_eq!(
            app.search.controller.query_for_page(1).q.as_deref(),
            Some("like:z9k2")
        );
    }

    fn sign_in_with_collections(
        app: &mut WalloraApp,
        username: &str,
        verification: UsernameVerification,
        collections: Vec<CollectionSummary>,
    ) {
        let (op_id, mut probe) = start_sign_in(app);
        probe.username = username.into();
        probe.verification = verification;
        probe.own_collections = Some(collections);
        let _ = app.update(Message::SignInProbeFinished {
            op_id,
            result: Ok(probe),
        });
    }

    fn deliver_collection_list(
        app: &mut WalloraApp,
        username: &str,
        result: Result<Vec<CollectionSummary>, ProviderError>,
    ) -> Task<Message> {
        let generation = app.collections.controller.list_generation();
        let scope = app.session.scope();
        app.update(Message::CollectionsUserListLoaded(Box::new(
            CollectionListResponse {
                generation,
                scope,
                username: username.to_string(),
                result,
            },
        )))
    }

    fn deliver_collection_items(
        app: &mut WalloraApp,
        page: u32,
        result: Result<SearchPage, ProviderError>,
    ) -> Task<Message> {
        let generation = app.collections.controller.items_generation();
        let scope = app.session.scope();
        app.update(Message::CollectionsItemsPageLoaded(Box::new(
            CollectionItemsResponse {
                generation,
                scope,
                page,
                result,
            },
        )))
    }

    #[test]
    fn collections_route_navigation_and_unverified_own_item_gating() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);

        let _ = app.update(Message::Navigate(Route::Collections));
        assert_eq!(app.route, Route::Collections);
        assert_eq!(app.active_gallery_kind(), Some(GalleryKind::Collections));
        let _ = app.view();

        for verification in [
            UsernameVerification::UnverifiablePrivate,
            UsernameVerification::UnverifiableEmpty,
            UsernameVerification::Inconclusive,
        ] {
            let own = if verification == UsernameVerification::UnverifiableEmpty {
                Vec::new()
            } else {
                vec![CollectionSummary {
                    id: 1,
                    label: "Default".into(),
                    views: 0,
                    public: false,
                    count: 2,
                }]
            };
            sign_in_with_collections(&mut app, "alice", verification, own.clone());
            assert_eq!(
                app.collections.controller.own_collections(),
                Some(own.as_slice())
            );
            assert_eq!(
                app.update(Message::CollectionsSelectOwn(1)).units(),
                0,
                "unverified account must not spawn own collection item fetches"
            );
            assert!(app.collections.page_in_flight.is_none());
            assert!(app.collections.controller.items().is_empty());
            assert_eq!(
                app.collections.controller.items_blocked(),
                Some(OwnItemsBlockedReason::Unverified(verification))
            );
            let _ = app.view();
        }

        // Verified account shows "Default" (unresolved Favorites) and loads own items.
        sign_in_with_collections(
            &mut app,
            "alice",
            UsernameVerification::Verified,
            vec![CollectionSummary {
                id: 1,
                label: "Default".into(),
                views: 2,
                public: true,
                count: 2,
            }],
        );
        let summary = &app.collections.controller.own_collections().unwrap()[0];
        assert_eq!(
            app.collections
                .controller
                .display_own_collection_label(summary),
            "Default"
        );
        assert!(app.update(Message::CollectionsSelectOwn(1)).units() > 0);
        assert_eq!(
            app.collections.page_in_flight.as_ref().map(|p| p.page),
            Some(1)
        );
        let _ =
            deliver_collection_items(&mut app, 1, Ok(sample_page(&["own1", "own2"], 1, 1, None)));
        assert_eq!(app.collections.controller.items().len(), 2);
        assert!(matches!(
            app.collections
                .controller
                .selected_collection()
                .map(|s| &s.source),
            Some(CollectionSource::Own { .. })
        ));
        let _ = app.view();
    }

    #[test]
    fn collections_browse_user_pagination_detail_back_and_keyboard_focus() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::Navigate(Route::Collections));

        // Invalid username validation blocks network calls.
        let _ = app.update(Message::CollectionsUsernameChanged("../bad".into()));
        assert_eq!(app.update(Message::CollectionsLoadUser).units(), 0);
        assert!(app.collections_username_error.is_some());
        let _ = app.view();

        // Load public collections for another user, select one, toggle purity, and paginate.
        let _ = app.update(Message::CollectionsUsernameChanged("curator".into()));
        assert!(app.update(Message::CollectionsLoadUser).units() > 0);
        assert_eq!(
            app.collections.controller.user_collections_status(),
            &CollectionListStatus::Loading
        );
        let _ = deliver_collection_list(
            &mut app,
            "curator",
            Ok(vec![CollectionSummary {
                id: 77,
                label: "Landscapes".into(),
                views: 15,
                public: true,
                count: 6,
            }]),
        );
        assert_eq!(
            app.collections.controller.user_collections_status(),
            &CollectionListStatus::Ready
        );
        let _ = app.view();

        assert!(
            app.update(Message::CollectionsSelectUserCollection(77))
                .units()
                > 0
        );
        let _ = deliver_collection_items(
            &mut app,
            1,
            Ok(sample_page(&["c1", "c2", "c3", "c4"], 1, 2, None)),
        );
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Collections,
            "c1",
            Ok(sample_loaded_thumb(false)),
        );

        // Toggle purity reloads page 1 with Sketchy enabled.
        assert!(
            app.update(Message::CollectionsTogglePurity(Purity::Sketchy))
                .units()
                > 0
        );
        assert!(app.collections.controller.purity().sketchy);
        let _ = deliver_collection_items(
            &mut app,
            1,
            Ok(sample_page(&["c1", "c2", "c3", "c4"], 1, 2, None)),
        );

        // Infinite scroll loads page 2 and stops at last_page = 2.
        let content_h = app.collections.metrics.total_content_height(4);
        assert!(
            app.update(Message::GalleryScrolled {
                kind: GalleryKind::Collections,
                offset_y: 220.0,
                viewport_width: 900.0,
                viewport_height: 580.0,
                content_height: content_h,
            })
            .units()
                > 0
        );
        let _ = deliver_collection_items(&mut app, 2, Ok(sample_page(&["c5", "c6"], 2, 2, None)));
        assert!(!app.collections.controller.can_load_more());
        let _ = app.view();

        // Keyboard focus suppression and Enter -> Detail -> Back to Collections.
        assert!(
            app.update(Message::RuntimeGalleryKey(GridKey::Down))
                .units()
                > 0
        );
        assert_eq!(
            app.update(Message::GalleryFocusChecked {
                kind: GalleryKind::Collections,
                key: GridKey::Down,
                gallery_focused: false,
            })
            .units(),
            0
        );
        assert_eq!(app.collections.selected, None);

        let _ = app.update(Message::GalleryFocusChecked {
            kind: GalleryKind::Collections,
            key: GridKey::Down,
            gallery_focused: true,
        });
        assert_eq!(app.collections.selected, Some(0));

        assert!(
            app.update(Message::GalleryFocusChecked {
                kind: GalleryKind::Collections,
                key: GridKey::Activate,
                gallery_focused: true,
            })
            .units()
                > 0
        );
        assert_eq!(app.route, Route::Detail(WallpaperId::new("c1")));
        let _ = app.view();

        let _ = app.update(Message::DetailBack);
        assert_eq!(app.route, Route::Collections);
        assert_eq!(app.collections.controller.items().len(), 6);
        assert_eq!(app.collections.selected, Some(0));
    }

    #[test]
    fn collections_and_detail_handoffs_open_validated_urls_and_report_errors() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        static HANDOFF_URLS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        HANDOFF_URLS.lock().unwrap().clear();
        app.launch_browser = |url| {
            wallora_windows::validate_wallhaven_handoff_url(url)?;
            HANDOFF_URLS.lock().unwrap().push(url.to_string());
            Ok(())
        };

        assert_eq!(
            CollectionUnsupportedAction::FavoriteToggle.label(),
            "Open on wallhaven.cc"
        );
        assert_eq!(
            CollectionUnsupportedAction::ManageCollections.label(),
            "Open on wallhaven.cc"
        );

        // Guest manage handoff points to wallhaven.cc root; account points to /user/{name}/favorites.
        let _ = app.update(Message::Navigate(Route::Collections));
        let _ = app.update(Message::CollectionsOpenManageHandOff);
        sign_in_with_collections(
            &mut app,
            "alice",
            UsernameVerification::Verified,
            Vec::new(),
        );
        let _ = app.update(Message::CollectionsOpenManageHandOff);

        // Detail favorite handoff opens https://wallhaven.cc/w/{id}.
        let _ = app.update(Message::Navigate(Route::Home));
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["fav9"], 1, 1, None)),
        );
        let _ = app.update(Message::GallerySelectTile {
            kind: GalleryKind::Home,
            index: 0,
        });
        let _ = app.update(Message::DetailOpenFavoriteHandOff);
        assert_eq!(
            *HANDOFF_URLS.lock().unwrap(),
            vec![
                "https://wallhaven.cc/".to_string(),
                "https://wallhaven.cc/user/alice/favorites".to_string(),
                "https://wallhaven.cc/w/fav9".to_string(),
            ]
        );

        app.launch_browser = |_| Err("browser unavailable".into());
        let _ = app.update(Message::DetailOpenFavoriteHandOff);
        assert!(
            app.session
                .notice()
                .unwrap()
                .message
                .contains("browser unavailable")
        );
    }

    #[test]
    fn collections_scope_transitions_and_refresh_downgrade_cancel_and_clear_state() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::Navigate(Route::Collections));

        sign_in_with_collections(
            &mut app,
            "alice",
            UsernameVerification::Verified,
            vec![CollectionSummary {
                id: 5,
                label: "Secret".into(),
                views: 0,
                public: false,
                count: 2,
            }],
        );
        let alice_id = app.session.active_account().unwrap().id.clone();

        // Populate loaded items, loaded thumb, in-flight thumb, in-flight page 2, and list lookup.
        let _ = app.update(Message::CollectionsSelectOwn(5));
        let _ = deliver_collection_items(&mut app, 1, Ok(sample_page(&["p1", "p2"], 1, 2, None)));
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Collections,
            "p1",
            Ok(sample_loaded_thumb(false)),
        );
        let (p2_cancel, p2_handle) = match app
            .collections
            .thumbnails
            .get(&WallpaperId::new("p2"))
            .unwrap()
        {
            ThumbnailEntry::InFlight { cancel, handle, .. } => (cancel.clone(), handle.clone()),
            _ => panic!("p2 should be in flight"),
        };
        let next_req = app.collections.controller.request_next_page().unwrap();
        let _ = app.spawn_collection_items_request(next_req);
        let items_handle = app
            .collections
            .page_in_flight
            .as_ref()
            .unwrap()
            .handle
            .clone();
        let _ = app.update(Message::CollectionsUsernameChanged("bob".into()));
        let _ = app.update(Message::CollectionsLoadUser);
        let list_handle = app
            .collections
            .list_in_flight
            .as_ref()
            .unwrap()
            .handle
            .clone();

        // SwitchToGuest cancels everything, clears private collection state, and keeps Alice saved.
        let _ = app.update(Message::SwitchToGuest);
        assert!(p2_cancel.is_cancelled());
        assert!(p2_handle.is_aborted());
        assert!(items_handle.is_aborted());
        assert!(list_handle.is_aborted());
        assert!(app.collections.thumbnails.is_empty());
        assert!(app.collections.controller.items().is_empty());
        assert!(app.collections.controller.selected_collection().is_none());
        assert!(app.collections_username_input.is_empty());
        assert_eq!(app.session.scope().kind, SessionKind::Guest);

        // SwitchAccount to saved Alice -> verify -> load items -> downgrade verification clears items.
        assert!(app.update(Message::SwitchAccount(alice_id)).units() > 0);
        let refresh_op = app.refresh_in_flight.as_ref().unwrap().id;
        let _ = app.update(Message::AccountRefreshFinished {
            op_id: refresh_op,
            payload: AccountRefreshPayload {
                request_scope: app.session.scope(),
                user_settings: Ok(sample_settings()),
                own_collections: Ok(vec![CollectionSummary {
                    id: 5,
                    label: "Secret".into(),
                    views: 0,
                    public: false,
                    count: 2,
                }]),
                identity_outcome: Some(IdentityCheckOutcome::Verified),
            },
        });
        let _ = app.update(Message::CollectionsSelectOwn(5));
        let _ = deliver_collection_items(&mut app, 1, Ok(sample_page(&["a1"], 1, 1, None)));
        assert_eq!(app.collections.controller.items().len(), 1);

        let _ = app.update(Message::RefreshAccount { reverify: true });
        let downgrade_op = app.refresh_in_flight.as_ref().unwrap().id;
        let _ = app.update(Message::AccountRefreshFinished {
            op_id: downgrade_op,
            payload: AccountRefreshPayload {
                request_scope: app.session.scope(),
                user_settings: Ok(sample_settings()),
                own_collections: Ok(vec![CollectionSummary {
                    id: 5,
                    label: "Secret".into(),
                    views: 0,
                    public: false,
                    count: 2,
                }]),
                identity_outcome: Some(IdentityCheckOutcome::UnverifiablePrivate),
            },
        });
        assert!(app.collections.controller.items().is_empty());
        assert!(app.collections.controller.selected_collection().is_none());
        assert_eq!(
            app.collections.controller.items_blocked(),
            Some(OwnItemsBlockedReason::Unverified(
                UsernameVerification::UnverifiablePrivate
            ))
        );

        // SignOut clears active session and collection state; 401 revocation clears private items.
        let _ = app.update(Message::SignOut);
        assert_eq!(app.session.scope().kind, SessionKind::Guest);
        assert!(app.collections.controller.own_collections().is_none());

        sign_in_with_collections(
            &mut app,
            "bob",
            UsernameVerification::Verified,
            vec![CollectionSummary {
                id: 9,
                label: "BobPrivate".into(),
                views: 0,
                public: false,
                count: 1,
            }],
        );
        let _ = app.update(Message::CollectionsSelectOwn(9));
        let _ = deliver_collection_items(&mut app, 1, Ok(sample_page(&["b1"], 1, 2, None)));
        let req = app.collections.controller.request_next_page().unwrap();
        let _ = app.spawn_collection_items_request(req);
        let _ = deliver_collection_items(&mut app, 2, Err(ProviderError::Unauthorized));
        assert_eq!(app.session.scope().kind, SessionKind::Guest);
        assert!(app.collections.controller.items().is_empty());
        assert!(app.collections.controller.selected_collection().is_none());
    }

    fn deliver_tag_metadata(
        app: &mut WalloraApp,
        tag_id: u64,
        result: Result<Tag, ProviderError>,
    ) -> Task<Message> {
        let generation = app.tag.controller.metadata_generation();
        let scope = app.session.scope();
        app.update(Message::TagMetadataLoaded(Box::new(TagMetadataResponse {
            generation,
            scope,
            tag_id,
            result,
        })))
    }

    fn deliver_tag_page(
        app: &mut WalloraApp,
        page: u32,
        result: Result<SearchPage, ProviderError>,
    ) -> Task<Message> {
        let generation = app.tag.controller.items_generation();
        let scope = app.session.scope();
        app.update(Message::TagPageLoaded(Box::new(PageResponse {
            generation,
            scope,
            page,
            result,
        })))
    }

    fn deliver_uploader_page(
        app: &mut WalloraApp,
        page: u32,
        result: Result<SearchPage, ProviderError>,
    ) -> Task<Message> {
        let generation = app.uploader.controller.generation();
        let scope = app.session.scope();
        app.update(Message::UploaderPageLoaded(Box::new(PageResponse {
            generation,
            scope,
            page,
            result,
        })))
    }

    #[test]
    fn detail_to_tag_page_round_trip_filters_handoff_and_search_work() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        static TAG_LAUNCHES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        TAG_LAUNCHES.lock().unwrap().clear();
        app.launch_browser = |url| {
            wallora_windows::validate_wallhaven_handoff_url(url)?;
            TAG_LAUNCHES.lock().unwrap().push(url.to_string());
            Ok(())
        };

        assert!(app.ensure_route_loaded(Route::Home).units() > 0);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["h1"], 1, 1, None)),
        );
        let _ = app.update(Message::GallerySelectTile {
            kind: GalleryKind::Home,
            index: 0,
        });
        assert_eq!(app.route, Route::Detail(WallpaperId::new("h1")));
        let _ = app.view();

        // Clicking tag 42 opens Route::Tag(42), starts metadata + id:42 page 1 fetch.
        assert!(
            app.update(Message::DetailSelectTag {
                id: 42,
                name: "landscape".to_string(),
            })
            .units()
                > 0
        );
        assert_eq!(app.route, Route::Tag(42));
        assert_eq!(app.active_gallery_kind(), Some(GalleryKind::Tag));
        assert_eq!(
            app.tag.controller.query_for_page(1).unwrap().q.as_deref(),
            Some("id:42")
        );
        let _ = app.view();

        // Metadata failure + retry, then successful load.
        let _ = deliver_tag_metadata(&mut app, 42, Err(ProviderError::Timeout));
        assert!(matches!(
            app.tag.controller.metadata_status(),
            TagMetadataStatus::Failed(ProviderError::Timeout)
        ));
        let _ = app.view();
        assert!(app.update(Message::TagRetryMetadata).units() > 0);
        let _ = deliver_tag_metadata(
            &mut app,
            42,
            Ok(Tag {
                id: 42,
                name: "landscape".to_string(),
                alias: "scenery".to_string(),
                category_id: 2,
                category: "Nature".to_string(),
                purity: Purity::Sfw,
                created_at: "2020-01-01 00:00:00".to_string(),
            }),
        );
        assert_eq!(
            app.tag.controller.tag().map(|t| t.alias.as_str()),
            Some("scenery")
        );

        // Deliver page 1, load thumbnail, scroll & infinite-scroll page 2.
        let _ = deliver_tag_page(
            &mut app,
            1,
            Ok(sample_page(&["t1", "t2", "t3", "t4"], 1, 2, None)),
        );
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Tag,
            "t1",
            Ok(sample_loaded_thumb(false)),
        );
        let _ = app.view();

        let content_h = app.tag.metrics.total_content_height(4);
        assert!(
            app.update(Message::GalleryScrolled {
                kind: GalleryKind::Tag,
                offset_y: 240.0,
                viewport_width: 1200.0,
                viewport_height: 580.0,
                content_height: content_h,
            })
            .units()
                > 0
        );
        let _ = deliver_tag_page(&mut app, 2, Ok(sample_page(&["t5"], 2, 2, None)));
        assert!(!app.tag.controller.can_load_more());
        assert_eq!(app.tag.controller.items().len(), 5);

        // Keyboard select & Enter opens Detail(t1); Back returns to Tag(42) preserving scroll & items.
        let _ = app.update(Message::GalleryFocusChecked {
            kind: GalleryKind::Tag,
            key: GridKey::Home,
            gallery_focused: true,
        });
        app.tag.metrics.scroll_y = 240.0;
        assert_eq!(app.tag.selected, Some(0));
        assert!(
            app.update(Message::GalleryFocusChecked {
                kind: GalleryKind::Tag,
                key: GridKey::Activate,
                gallery_focused: true,
            })
            .units()
                > 0
        );
        assert_eq!(app.route, Route::Detail(WallpaperId::new("t1")));
        let _ = app.view();

        let back_to_tag = app.update(Message::DetailBack);
        assert!(back_to_tag.units() > 0);
        assert_eq!(app.route, Route::Tag(42));
        assert_eq!(app.tag.controller.items().len(), 5);
        assert_eq!(app.tag.metrics.scroll_y, 240.0);
        assert_eq!(app.tag.selected, Some(0));
        assert!(matches!(
            app.tag.thumbnails.get(&WallpaperId::new("t1")),
            Some(ThumbnailEntry::Loaded { .. })
        ));

        // Purity/sorting/order/toplist controls keep metadata intact and reload items.
        assert!(
            app.update(Message::TagTogglePurity(Purity::Sketchy))
                .units()
                > 0
        );
        assert!(app.tag.controller.purity().sketchy);
        assert!(app.update(Message::TagSelectOrder(SortOrder::Asc)).units() > 0);
        assert_eq!(app.tag.controller.order(), Some(SortOrder::Asc));
        assert!(
            app.update(Message::TagSelectTopRange(TopRange::OneWeek))
                .units()
                > 0
        );
        assert_eq!(app.tag.controller.sorting(), Sorting::Toplist);
        assert_eq!(app.tag.controller.top_range(), TopRange::OneWeek);
        assert!(app.tag.controller.tag().is_some());

        // Empty state renders cleanly.
        let _ = deliver_tag_page(&mut app, 1, Ok(sample_page(&[], 1, 1, None)));
        assert_eq!(*app.tag.controller.items_status(), DiscoveryStatus::Empty);
        let _ = app.view();

        // Tag Directory hand-off opens https://wallhaven.cc/tags.
        let _ = app.update(Message::TagOpenDirectoryHandOff);
        assert_eq!(
            *TAG_LAUNCHES.lock().unwrap(),
            vec!["https://wallhaven.cc/tags".to_string()]
        );

        // TagBack returns to Detail(h1), and DetailBack returns to Home.
        assert!(app.update(Message::TagBack).units() > 0);
        assert_eq!(app.route, Route::Detail(WallpaperId::new("h1")));
        let _ = app.update(Message::DetailBack);
        assert_eq!(app.route, Route::Home);
    }

    #[test]
    fn detail_to_uploader_page_round_trip_collections_handoff_and_search_work() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        static UP_LAUNCHES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        UP_LAUNCHES.lock().unwrap().clear();
        app.launch_browser = |url| {
            wallora_windows::validate_wallhaven_handoff_url(url)?;
            UP_LAUNCHES.lock().unwrap().push(url.to_string());
            Ok(())
        };

        assert!(app.ensure_route_loaded(Route::Home).units() > 0);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["h2"], 1, 1, None)),
        );
        let _ = app.update(Message::GallerySelectTile {
            kind: GalleryKind::Home,
            index: 0,
        });
        let op_id = match &app.detail.as_ref().unwrap().metadata {
            DetailMetadataState::Loading { op_id, .. } => *op_id,
            _ => panic!("expected detail metadata loading"),
        };
        let scope = app.session.scope();
        let _ = app.update(Message::DetailMetadataLoaded {
            op_id,
            scope,
            id: WallpaperId::new("h2"),
            result: Box::new(Ok(sample_detail_wallpaper("h2", Purity::Sfw))),
        });
        let _ = app.view();

        // Detail tagging/moderation hand-off opens https://wallhaven.cc/w/h2.
        let _ = app.update(Message::DetailOpenTagModerationHandOff);

        // Invalid uploader username warns without leaving Detail.
        assert_eq!(
            app.update(Message::DetailSelectUploader("../bad".to_string()))
                .units(),
            1,
            "only the notice expiry timer"
        );
        assert_eq!(app.route, Route::Detail(WallpaperId::new("h2")));
        assert!(app.session.notice().is_some());

        // Clicking valid uploader opens Route::Uploader("artist_one") with q=@artist_one.
        assert!(
            app.update(Message::DetailSelectUploader("artist_one".to_string()))
                .units()
                > 0
        );
        assert_eq!(app.route, Route::Uploader("artist_one".to_string()));
        assert_eq!(app.active_gallery_kind(), Some(GalleryKind::Uploader));
        assert_eq!(
            app.uploader
                .controller
                .query_for_page(1)
                .unwrap()
                .q
                .as_deref(),
            Some("@artist_one")
        );

        let _ = deliver_uploader_page(
            &mut app,
            1,
            Ok(sample_page(&["u1", "u2", "u3", "u4"], 1, 2, None)),
        );
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Uploader,
            "u1",
            Ok(sample_loaded_thumb(false)),
        );
        let _ = app.view();

        let content_h = app.uploader.metrics.total_content_height(4);
        assert!(
            app.update(Message::GalleryScrolled {
                kind: GalleryKind::Uploader,
                offset_y: 260.0,
                viewport_width: 1200.0,
                viewport_height: 580.0,
                content_height: content_h,
            })
            .units()
                > 0
        );
        let _ = deliver_uploader_page(&mut app, 2, Ok(sample_page(&["u5"], 2, 2, None)));
        assert_eq!(app.uploader.controller.items().len(), 5);

        // Click tile on Uploader -> Detail -> Back returns to Uploader preserving scroll & items.
        app.uploader.metrics.scroll_y = 260.0;
        assert!(
            app.update(Message::GallerySelectTile {
                kind: GalleryKind::Uploader,
                index: 1,
            })
            .units()
                > 0
        );
        assert_eq!(app.route, Route::Detail(WallpaperId::new("u2")));
        let _ = app.view();

        assert!(app.update(Message::DetailBack).units() > 0);
        assert_eq!(app.route, Route::Uploader("artist_one".to_string()));
        assert_eq!(app.uploader.controller.items().len(), 5);
        assert_eq!(app.uploader.metrics.scroll_y, 260.0);
        assert_eq!(app.uploader.selected, Some(1));

        // Purity/sorting/order controls + Profile hand-off.
        assert!(
            app.update(Message::UploaderTogglePurity(Purity::Sketchy))
                .units()
                > 0
        );
        assert!(app.uploader.controller.purity().sketchy);
        assert!(
            app.update(Message::UploaderSelectSorting(Sorting::Favorites))
                .units()
                > 0
        );
        assert_eq!(app.uploader.controller.sorting(), Sorting::Favorites);
        let _ = app.update(Message::UploaderOpenProfileHandOff);

        assert_eq!(
            *UP_LAUNCHES.lock().unwrap(),
            vec![
                "https://wallhaven.cc/w/h2".to_string(),
                "https://wallhaven.cc/user/artist_one".to_string(),
            ]
        );

        // UploaderBack returns to Detail(h2), then re-enter Uploader and jump to public collections & search.
        assert!(app.update(Message::UploaderBack).units() > 0);
        assert_eq!(app.route, Route::Detail(WallpaperId::new("h2")));
        assert!(
            app.update(Message::DetailSelectUploader("artist_one".to_string()))
                .units()
                > 0
        );
        assert!(app.update(Message::UploaderViewPublicCollections).units() > 0);
        assert_eq!(app.route, Route::Collections);
        assert_eq!(app.collections_username_input, "artist_one");
        assert_eq!(
            app.collections.controller.user_collections_status(),
            &CollectionListStatus::Loading
        );
        assert!(app.collections.list_in_flight.is_some());

        // Jump from Uploader -> Search @artist_one.
        assert!(
            app.update(Message::DetailSelectUploader("artist_one".to_string()))
                .units()
                > 0
        );
        assert!(app.update(Message::UploaderSearchUploads).units() > 0);
        assert_eq!(app.route, Route::Search);
        assert_eq!(app.search_query_input, "@artist_one");
        assert_eq!(
            app.search.controller.query_for_page(1).q.as_deref(),
            Some("@artist_one")
        );
    }

    #[test]
    fn tag_and_uploader_scope_transitions_cancel_tasks_and_clear_textures() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        sign_in(&mut app, "alice");
        let alice_id = app.session.active_account().unwrap().id.clone();
        sign_in(&mut app, "bob");

        // Open Tag(10), populate metadata + loaded texture + in-flight thumb + in-flight page 2 + metadata retry.
        assert!(
            app.update(Message::DetailSelectTag {
                id: 10,
                name: "scenery".to_string(),
            })
            .units()
                > 0
        );
        let _ = deliver_tag_metadata(&mut app, 10, Err(ProviderError::Network));
        assert!(app.update(Message::TagRetryMetadata).units() > 0);
        let tag_meta_handle = app.tag.metadata_in_flight.as_ref().unwrap().handle.clone();

        let _ = deliver_tag_page(&mut app, 1, Ok(sample_page(&["tg1", "tg2"], 1, 2, None)));
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Tag,
            "tg1",
            Ok(sample_loaded_thumb(false)),
        );
        let (tg2_cancel, tg2_handle) = match app.tag.thumbnails.get(&WallpaperId::new("tg2")) {
            Some(ThumbnailEntry::InFlight { cancel, handle, .. }) => {
                (cancel.clone(), handle.clone())
            }
            _ => panic!("tg2 should be in flight"),
        };
        let next_tag_req = app.tag.controller.request_next_page().unwrap();
        let _ = app.spawn_tag_page_request(next_tag_req);
        let tag_page_handle = app.tag.page_in_flight.as_ref().unwrap().handle.clone();

        // Also populate Uploader("curator") in-flight work & texture before returning to Tag(10).
        assert!(
            app.update(Message::DetailSelectUploader("curator".to_string()))
                .units()
                > 0
        );
        let _ = deliver_uploader_page(&mut app, 1, Ok(sample_page(&["up1", "up2"], 1, 2, None)));
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Uploader,
            "up1",
            Ok(sample_loaded_thumb(false)),
        );
        let (up2_cancel, up2_handle) = match app.uploader.thumbnails.get(&WallpaperId::new("up2")) {
            Some(ThumbnailEntry::InFlight { cancel, handle, .. }) => {
                (cancel.clone(), handle.clone())
            }
            _ => panic!("up2 should be in flight"),
        };
        let next_up_req = app.uploader.controller.request_next_page().unwrap();
        let _ = app.spawn_uploader_page_request(next_up_req);
        let up_page_handle = app.uploader.page_in_flight.as_ref().unwrap().handle.clone();

        // SwitchAccount while on Uploader cancels both Tag and Uploader tasks, clears textures, and reloads Uploader.
        assert!(app.update(Message::SwitchAccount(alice_id)).units() > 0);
        assert!(tag_meta_handle.is_aborted());
        assert!(tag_page_handle.is_aborted());
        assert!(tg2_cancel.is_cancelled());
        assert!(tg2_handle.is_aborted());
        assert!(app.tag.thumbnails.is_empty());
        assert!(app.tag.controller.items().is_empty());
        assert_eq!(
            app.tag.controller.metadata_status(),
            &TagMetadataStatus::Idle
        );

        assert!(up_page_handle.is_aborted());
        assert!(up2_cancel.is_cancelled());
        assert!(up2_handle.is_aborted());
        assert!(app.uploader.thumbnails.is_empty());
        assert_eq!(
            app.uploader.page_in_flight.as_ref().map(|p| &p.scope),
            Some(&app.session.scope())
        );

        // 401 revocation on UploaderPageLoaded transitions to Guest and reloads under Guest.
        let _ = deliver_uploader_page(&mut app, 1, Err(ProviderError::Unauthorized));
        assert_eq!(app.session.scope().kind, SessionKind::Guest);
        assert_eq!(
            app.uploader.page_in_flight.as_ref().map(|p| &p.scope.kind),
            Some(&SessionKind::Guest)
        );

        // Switch to Tag, SignIn, 401 revocation on TagMetadataLoaded, SignOut.
        assert!(
            app.update(Message::DetailSelectTag {
                id: 10,
                name: "scenery".to_string(),
            })
            .units()
                > 0
        );
        sign_in(&mut app, "carol");
        assert_eq!(app.route, Route::Tag(10));
        assert!(app.tag.metadata_in_flight.is_some());
        assert!(app.tag.page_in_flight.is_some());
        let _ = deliver_tag_metadata(&mut app, 10, Err(ProviderError::Unauthorized));
        assert_eq!(app.session.scope().kind, SessionKind::Guest);
        assert_eq!(
            app.tag.metadata_in_flight.as_ref().map(|p| &p.scope.kind),
            Some(&SessionKind::Guest)
        );
        assert_eq!(
            app.tag.page_in_flight.as_ref().map(|p| &p.scope.kind),
            Some(&SessionKind::Guest)
        );

        // SwitchToGuest after SignIn aborts tag requests and reloads as Guest.
        sign_in(&mut app, "dave");
        let dave_meta = app.tag.metadata_in_flight.as_ref().unwrap().handle.clone();
        let dave_page = app.tag.page_in_flight.as_ref().unwrap().handle.clone();
        let _ = app.update(Message::SwitchToGuest);
        assert!(dave_meta.is_aborted());
        assert!(dave_page.is_aborted());
        assert_eq!(app.session.scope().kind, SessionKind::Guest);
    }

    #[test]
    fn offline_connectivity_preserves_warm_items_marks_loaded_cached_and_recovers_on_retry() {
        let paths = TestPaths::new();
        let host = CacheHost::new().expect("cache runtime");
        let mut app = test_app_with_cache(&paths, &host);
        let _ = app.ensure_route_loaded(Route::Home);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["h1", "h2"], 1, 2, None)),
        );
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Home,
            "h1",
            Ok(sample_loaded_thumb(false)),
        );
        assert_eq!(app.connectivity, CacheConnectivity::Online);
        assert!(!app.gallery_offline_cached_visible(GalleryKind::Home));

        // Explicit refresh keeps warm items and loaded thumbnails while refetching.
        let _ = app.update(Message::GalleryRefresh(GalleryKind::Home));
        assert_eq!(app.home.controller.items().len(), 2);
        assert!(matches!(
            app.home.thumbnails.get(&WallpaperId::new("h1")),
            Some(ThumbnailEntry::Loaded { stale: false, .. })
        ));

        // Current network failure switches to Offline without discarding warm items/thumbnails.
        let _ = deliver_page(&mut app, GalleryKind::Home, 1, Err(ProviderError::Network));
        assert_eq!(app.connectivity, CacheConnectivity::Offline);
        assert!(app.gallery_offline_cached_visible(GalleryKind::Home));
        assert_eq!(app.home.controller.items().len(), 2);
        assert!(matches!(
            app.home.thumbnails.get(&WallpaperId::new("h1")),
            Some(ThumbnailEntry::Loaded { stale: true, .. })
        ));
        let _ = app.view();

        // Retry succeeds with replacement page 1 -> recovers Online, prunes old IDs, clears stale.
        let _ = app.update(Message::GalleryRetry(GalleryKind::Home));
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["h2", "h3"], 1, 2, None)),
        );
        assert_eq!(app.connectivity, CacheConnectivity::Online);
        assert!(!app.gallery_offline_cached_visible(GalleryKind::Home));
        assert!(!app.home.thumbnails.contains_key(&WallpaperId::new("h1")));

        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Home,
            "h2",
            Ok(sample_loaded_thumb(false)),
        );
        assert!(matches!(
            app.home.thumbnails.get(&WallpaperId::new("h2")),
            Some(ThumbnailEntry::Loaded { stale: false, .. })
        ));
    }

    #[test]
    fn non_connectivity_errors_cache_hits_cancellations_and_stale_responses_do_not_toggle_connectivity()
     {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.ensure_route_loaded(Route::Home);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["h1", "h2"], 1, 2, None)),
        );

        // 403, 429, and 401 never mark offline.
        let _ = app.update(Message::GalleryRefresh(GalleryKind::Home));
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Err(ProviderError::Forbidden),
        );
        assert_eq!(app.connectivity, CacheConnectivity::Online);

        let _ = app.update(Message::GalleryRefresh(GalleryKind::Home));
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Err(ProviderError::RateLimited { retry_after: None }),
        );
        assert_eq!(app.connectivity, CacheConnectivity::Online);

        // Stale-generation or stale-scope network errors never flip connectivity.
        let stale_gen = app.home.controller.generation().saturating_sub(1);
        let guest_scope = app.session.scope();
        let _ = app.update(Message::DiscoveryPageLoaded {
            kind: GalleryKind::Home,
            response: Box::new(PageResponse {
                generation: stale_gen,
                scope: guest_scope.clone(),
                page: 1,
                result: Err(ProviderError::Timeout),
            }),
        });
        assert_eq!(app.connectivity, CacheConnectivity::Online);

        // Cancelled thumbnail does not flip connectivity.
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Home,
            "h2",
            Err(ImagePipelineError::Cancelled),
        );
        assert_eq!(app.connectivity, CacheConnectivity::Online);

        // Sign in, load page 1 so h1 is InFlight, go offline with current-scope Timeout on page 2,
        // then verify stale-scope Ok, 401, and cache hits preserve Offline state.
        sign_in(&mut app, "alice");
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["h1", "h2"], 1, 2, None)),
        );
        let next_req = app.home.controller.request_next_page().unwrap();
        let _ = app.spawn_page_request(GalleryKind::Home, next_req);
        let _ = deliver_page(&mut app, GalleryKind::Home, 2, Err(ProviderError::Timeout));
        assert_eq!(app.connectivity, CacheConnectivity::Offline);

        let _ = app.update(Message::DiscoveryPageLoaded {
            kind: GalleryKind::Home,
            response: Box::new(PageResponse {
                generation: 1,
                scope: guest_scope,
                page: 1,
                result: Ok(sample_page(&["stale"], 1, 1, None)),
            }),
        });
        assert_eq!(app.connectivity, CacheConnectivity::Offline);

        // Cache hit while offline keeps Offline state and renders stale badge.
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Home,
            "h1",
            Ok(LoadedThumbnail {
                handle: iced_image::Handle::from_rgba(1, 1, vec![10, 20, 30, 255]),
                stale: true,
                source: ImageSource::Cache,
            }),
        );
        assert_eq!(app.connectivity, CacheConnectivity::Offline);
        assert!(matches!(
            app.home.thumbnails.get(&WallpaperId::new("h1")),
            Some(ThumbnailEntry::Loaded { stale: true, .. })
        ));

        // 401 on current scope revokes Alice to Guest without clearing Offline (until live net Ok).
        let retry_req = app.home.controller.retry().unwrap();
        let _ = app.spawn_page_request(GalleryKind::Home, retry_req);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            2,
            Err(ProviderError::Unauthorized),
        );
        assert_eq!(app.session.scope().kind, SessionKind::Guest);
        assert_eq!(app.connectivity, CacheConnectivity::Offline);
    }

    #[test]
    fn detail_more_like_this_403_handoff_is_contextual_to_current_matching_request() {
        static OPENED_URLS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        fn record_url(url: &str) -> Result<(), String> {
            OPENED_URLS.lock().unwrap().push(url.to_string());
            Ok(())
        }

        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        app.launch_browser = record_url;

        let _ = app.ensure_route_loaded(Route::Home);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["w123"], 1, 1, None)),
        );
        let _ = app.update(Message::GallerySelectTile {
            kind: GalleryKind::Home,
            index: 0,
        });
        let _ = app.update(Message::DetailMoreLikeThis(WallpaperId::new("w123")));

        assert_eq!(app.route, Route::Search);
        assert_eq!(app.search_query_input, "like:w123");
        let like_gen = app.search.controller.generation();
        let like_scope = app.session.scope();

        // Stale-generation 403 must NOT activate the similarity hand-off.
        let _ = app.update(Message::DiscoveryPageLoaded {
            kind: GalleryKind::Search,
            response: Box::new(PageResponse {
                generation: like_gen.saturating_sub(1),
                scope: like_scope.clone(),
                page: 1,
                result: Err(ProviderError::Forbidden),
            }),
        });
        assert!(
            app.similarity_context
                .as_ref()
                .is_some_and(|ctx| !ctx.denied)
        );

        // Matching 403 activates the similarity hand-off and launches validated wallhaven.cc URL.
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Err(ProviderError::Forbidden),
        );
        assert!(
            app.similarity_context
                .as_ref()
                .is_some_and(|ctx| ctx.denied && ctx.wallpaper_id == WallpaperId::new("w123"))
        );
        let _ = app.view();

        let _ = app.update(Message::SearchOpenSimilarWallpaperHandOff(
            WallpaperId::new("w123"),
        ));
        assert_eq!(
            OPENED_URLS.lock().unwrap().last().map(String::as_str),
            Some("https://wallhaven.cc/w/w123")
        );

        let _ = app.update(Message::GalleryRefresh(GalleryKind::Search));
        assert!(
            app.similarity_context
                .as_ref()
                .is_some_and(|ctx| !ctx.denied)
        );
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Err(ProviderError::Forbidden),
        );
        assert!(
            app.similarity_context
                .as_ref()
                .is_some_and(|ctx| ctx.denied)
        );

        // Submitting an unrelated query clears similarity context; an unrelated 403 never shows it.
        let _ = app.update(Message::SearchQueryChanged("landscape".to_string()));
        let _ = app.update(Message::SearchSubmit);
        assert!(app.similarity_context.is_none());
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Err(ProviderError::Forbidden),
        );
        assert!(app.similarity_context.is_none());
    }

    #[test]
    fn step_b_headless_focus_single_gallery_stop_overlays_ctrl_f_escape_and_back_restoration() {
        use iced::advanced::layout::{self, Layout};
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::operation::{self, focusable};
        use iced::advanced::widget::{Operation, Tree};
        use iced::{Font, Pixels};

        fn headless_renderer() -> iced::Renderer {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime")
                .block_on(<iced::Renderer as Headless>::new(
                    Font::default(),
                    Pixels(16.0),
                    Some("tiny-skia"),
                ))
                .expect("tiny-skia")
        }

        fn run_app_op<T: Send + 'static>(
            app: &WalloraApp,
            tree: &mut Tree,
            renderer: &iced::Renderer,
            bounds: Size,
            op: impl Operation<T> + 'static,
        ) -> Option<T> {
            let mut ui = app.view();
            tree.diff(&ui);
            let mut current: Box<dyn Operation<T>> = Box::new(op);
            loop {
                let node = ui.as_widget_mut().layout(
                    tree,
                    renderer,
                    &layout::Limits::new(Size::ZERO, bounds),
                );
                {
                    let mut erased = operation::black_box(current.as_mut());
                    ui.as_widget_mut()
                        .operate(tree, Layout::new(&node), renderer, &mut erased);
                }
                match current.finish() {
                    operation::Outcome::None => return None,
                    operation::Outcome::Some(v) => return Some(v),
                    operation::Outcome::Chain(next) => current = next,
                }
            }
        }

        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let renderer = headless_renderer();

        // Populate Home with 12 wallpapers; verify gallery exposes only ONE Tab stop.
        let _ = app.ensure_route_loaded(Route::Home);
        let ids: Vec<String> = (0..12).map(|i| format!("w{i:02}")).collect();
        let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&id_refs, 1, 2, None)),
        );

        let bounds_1280 = Size::new(1280.0, 800.0);
        let _ = app.update(Message::WindowResized(bounds_1280));
        let mut tree = Tree::new(app.view());
        let focus_count = run_app_op(&app, &mut tree, &renderer, bounds_1280, focusable::count())
            .map(|c| c.total)
            .unwrap_or(0);
        // Traffic lights (3) + rail (7) + top toolbar (2) + feed tools (5) + gallery (1) +
        // Load more (1).
        assert_eq!(
            focus_count, 19,
            "unexpected focus stop count: {focus_count}"
        );

        // Adding more items keeps the exact same single gallery focus stop.
        let more_ids: Vec<String> = (0..24).map(|i| format!("w{i:02}")).collect();
        let more_refs: Vec<&str> = more_ids.iter().map(String::as_str).collect();
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            2,
            Ok(sample_page(&more_refs, 2, 2, None)),
        );
        let focus_count_24 =
            run_app_op(&app, &mut tree, &renderer, bounds_1280, focusable::count())
                .map(|c| c.total)
                .unwrap_or(0);
        assert_eq!(focus_count_24, focus_count);

        // Tabbing into gallery focus ID allows arrow navigation; outside it does not.
        run_app_op(
            &app,
            &mut tree,
            &renderer,
            bounds_1280,
            focusable::focus::<()>(app.home.focus_id.clone()),
        );
        let is_gallery_focused = run_app_op(
            &app,
            &mut tree,
            &renderer,
            bounds_1280,
            focusable::is_focused(app.home.focus_id.clone()),
        )
        .unwrap_or(false);
        assert!(is_gallery_focused);

        // Ctrl+F switches to Search and focuses search query input.
        let evt_ctrl_f = iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: iced::keyboard::Key::Character("f".into()),
            modified_key: iced::keyboard::Key::Character("f".into()),
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::KeyF),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::COMMAND,
            text: None,
            repeat: false,
        });
        assert!(matches!(
            app_keyboard_event(
                evt_ctrl_f.clone(),
                iced::event::Status::Ignored,
                iced::window::Id::unique()
            ),
            Some(Message::FocusSearchShortcut)
        ));
        assert!(
            app_keyboard_event(
                evt_ctrl_f,
                iced::event::Status::Captured,
                iced::window::Id::unique(),
            )
            .is_none()
        );
        let _ = app.update(Message::FocusSearchShortcut);
        assert_eq!(app.route, Route::Search);
        run_app_op(
            &app,
            &mut tree,
            &renderer,
            bounds_1280,
            focusable::focus::<()>(app.search_input_ids.query.clone()),
        );
        assert_eq!(
            run_app_op(
                &app,
                &mut tree,
                &renderer,
                bounds_1280,
                focusable::find_focused()
            ),
            Some(app.search_input_ids.query.clone())
        );

        // Type query, open Search Filters modal overlay, verify background is Inert.
        let _ = app.update(Message::SearchQueryChanged("mountains".to_string()));
        let _ = app.update(Message::SearchSubmit);
        let ids: Vec<String> = (0..40).map(|i| format!("s{i:02}")).collect();
        let search_ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&search_ids, 1, 2, None)),
        );
        let scroll_id = app.search.scrollable_id.clone();
        run_app_op(
            &app,
            &mut tree,
            &renderer,
            bounds_1280,
            operation::scrollable::scroll_to::<()>(
                scroll_id.clone(),
                AbsoluteOffset {
                    x: None,
                    y: Some(400.0),
                },
            ),
        );

        struct GalleryOffset {
            id: Id,
            y: Option<f32>,
        }
        impl Operation<f32> for GalleryOffset {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<f32>)) {
                visit(self);
            }

            fn scrollable(
                &mut self,
                id: Option<&Id>,
                _bounds: iced::Rectangle,
                _content_bounds: iced::Rectangle,
                translation: iced::Vector,
                _state: &mut dyn operation::Scrollable,
            ) {
                if id == Some(&self.id) {
                    self.y = Some(translation.y);
                }
            }

            fn finish(&self) -> operation::Outcome<f32> {
                self.y
                    .map_or(operation::Outcome::None, operation::Outcome::Some)
            }
        }
        let offset = |app: &WalloraApp, tree: &mut Tree| {
            run_app_op(
                app,
                tree,
                &renderer,
                bounds_1280,
                GalleryOffset {
                    id: scroll_id.clone(),
                    y: None,
                },
            )
        };
        assert_eq!(offset(&app, &mut tree), Some(400.0));
        let gallery_focus_id = app.search.focus_id.clone();
        run_app_op(
            &app,
            &mut tree,
            &renderer,
            bounds_1280,
            focusable::focus::<()>(gallery_focus_id.clone()),
        );
        for connectivity in [CacheConnectivity::Offline, CacheConnectivity::Online] {
            app.set_connectivity(connectivity);
            assert_eq!(offset(&app, &mut tree), Some(400.0));
            assert_eq!(
                run_app_op(
                    &app,
                    &mut tree,
                    &renderer,
                    bounds_1280,
                    focusable::find_focused(),
                ),
                Some(gallery_focus_id.clone()),
            );
        }
        let _ = app.update(Message::SearchToggleFiltersPanel);
        assert_eq!(app.active_overlay, Some(ActiveOverlay::SearchFilters));
        run_app_op(
            &app,
            &mut tree,
            &renderer,
            bounds_1280,
            focusable::focus::<()>(app.search_input_ids.atleast.clone()),
        );
        // Header Home button is isolated while overlay is active, so focusing it has no effect.
        run_app_op(
            &app,
            &mut tree,
            &renderer,
            bounds_1280,
            focusable::focus::<()>(app.header_ids.home.clone()),
        );
        assert_ne!(
            run_app_op(
                &app,
                &mut tree,
                &renderer,
                bounds_1280,
                focusable::find_focused()
            ),
            Some(app.header_ids.home.clone())
        );

        {
            let mut ui = app.view();
            tree.diff(&ui);
            let node = ui.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, bounds_1280),
            );
            let layout = Layout::new(&node);
            let card = layout
                .children()
                // Root layers: ambient backdrop, shell, scrim, then the modal card.
                .nth(3)
                .unwrap()
                .children()
                .next()
                .unwrap()
                .bounds();
            let press =
                iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
            for (point, expect_dismiss) in [
                (iced::Point::new(card.x + 4.0, card.y + 4.0), false),
                (iced::Point::new(2.0, 2.0), true),
            ] {
                let mut messages = Vec::new();
                ui.as_widget_mut().update(
                    &mut tree,
                    &press,
                    layout,
                    iced::mouse::Cursor::Available(point),
                    &renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut iced::advanced::Shell::new(&mut messages),
                    &iced::Rectangle::with_size(bounds_1280),
                );
                assert_eq!(
                    messages
                        .iter()
                        .any(|msg| matches!(msg, Message::DismissOverlay)),
                    expect_dismiss,
                    "only clicks outside the modal card should dismiss it",
                );
            }
        }

        // A focused text input captures Escape. The same event must dismiss the overlay.
        let escape = iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape);
        let event = iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            key: escape.clone(),
            modified_key: escape,
            physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Escape),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        });
        let dismiss = app_keyboard_event(
            event,
            iced::event::Status::Captured,
            iced::window::Id::unique(),
        )
        .expect("captured Escape must still reach the app while an overlay is open");
        let _ = app.update(dismiss);
        assert_eq!(app.active_overlay, None);
        assert_eq!(app.search_query_input, "mountains");
        assert_eq!(offset(&app, &mut tree), Some(400.0));
        run_app_op(
            &app,
            &mut tree,
            &renderer,
            bounds_1280,
            focusable::focus::<()>(app.search_filters_button_id.clone()),
        );
        assert_eq!(
            run_app_op(
                &app,
                &mut tree,
                &renderer,
                bounds_1280,
                focusable::find_focused()
            ),
            Some(app.search_filters_button_id.clone())
        );

        // Compact 720x370 keeps Browse, Search, Collections, Account, and Settings visible inline;
        // narrower overflow (< HEADER_SETTINGS_INLINE_MIN_WIDTH) moves Settings behind Menu.
        let bounds_720 = Size::new(720.0, 370.0);
        let _ = app.update(Message::WindowResized(bounds_720));
        assert!(app.layout.is_compact_width());
        assert!(app.layout.compact_height);
        assert!(!app.layout.show_settings_in_menu());

        let bounds_overflow = Size::new(540.0, 370.0);
        let _ = app.update(Message::WindowResized(bounds_overflow));
        assert!(app.layout.show_settings_in_menu());
        let _ = app.update(Message::ToggleCompactMenu);
        assert_eq!(app.active_overlay, Some(ActiveOverlay::CompactMenu));
        let _ = app.update(Message::EscapePressed { captured: false });
        assert_eq!(app.active_overlay, None);

        // Back restoration: scroll_y + selected_id preserved; if selected_id disappears, picks first visible tile; if empty, focuses query/retry.
        let _ = app.update(Message::WindowResized(bounds_1280));
        let _ = app.update(Message::SearchQueryChanged("coast".to_string()));
        let _ = app.update(Message::SearchSubmit);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&id_refs, 1, 2, None)),
        );
        app.search.metrics.scroll_y = 224.0;
        let _ = app.update(Message::GallerySelectTile {
            kind: GalleryKind::Search,
            index: 5,
        });
        assert_eq!(app.search.selected_id, Some(WallpaperId::new("w05")));
        assert_eq!(app.route, Route::Detail(WallpaperId::new("w05")));

        let back_task = app.update(Message::DetailBack);
        assert!(back_task.units() > 0);
        assert_eq!(app.route, Route::Search);
        assert_eq!(app.search.selected, Some(5));
        assert_eq!(app.search.selected_id, Some(WallpaperId::new("w05")));
        assert_eq!(app.search.metrics.scroll_y, 224.0);

        // Simulate item disappearing before Back -> falls back to first visible tile.
        app.search.selected_id = Some(WallpaperId::new("removed_id"));
        let _ = app.restore_gallery_view(GalleryKind::Search);
        let expected_first_vis = app.search.metrics.visible_item_range(12).start;
        assert_eq!(app.search.selected, Some(expected_first_vis));
        assert_eq!(
            app.search.selected_id,
            Some(app.search.controller.items()[expected_first_vis].id.clone())
        );
    }

    #[test]
    fn step_c_acceptance_compact_720x370_pixel_geometry_and_selection_vs_focus_contrast() {
        use iced::advanced::layout::{self, Layout};
        use iced::advanced::mouse;
        use iced::advanced::renderer::{Headless, Style as RendererStyle};
        use iced::advanced::widget::operation::{self, Focusable, focusable};
        use iced::advanced::widget::{Operation, Tree};
        use iced::{Font, Pixels, Rectangle};

        struct FindBounds {
            target: Id,
            found: Option<Rectangle>,
        }

        impl Operation<Rectangle> for FindBounds {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Rectangle>)) {
                operate(self);
            }

            fn focusable(
                &mut self,
                id: Option<&Id>,
                bounds: Rectangle,
                _state: &mut dyn Focusable,
            ) {
                if id == Some(&self.target) {
                    self.found = Some(bounds);
                }
            }

            fn finish(&self) -> operation::Outcome<Rectangle> {
                match self.found {
                    Some(bounds) => operation::Outcome::Some(bounds),
                    None => operation::Outcome::None,
                }
            }
        }

        fn headless_renderer() -> iced::Renderer {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime")
                .block_on(<iced::Renderer as Headless>::new(
                    Font::default(),
                    Pixels(16.0),
                    Some("tiny-skia"),
                ))
                .expect("tiny-skia")
        }

        fn theme_fixture_art(r: u8, g: u8, b: u8) -> Vec<u8> {
            // Realistic image dimensions and flat synthetic colors; no network or user images.
            let mut rgba = Vec::with_capacity(160 * 100 * 4);
            for _ in 0..160 * 100 {
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
            rgba
        }

        fn solid_thumb(r: u8, g: u8, b: u8) -> LoadedThumbnail {
            LoadedThumbnail {
                handle: iced_image::Handle::from_rgba(160, 100, theme_fixture_art(r, g, b)),
                stale: false,
                source: ImageSource::Network,
            }
        }

        fn measure_and_render(
            app: &WalloraApp,
            renderer: &mut iced::Renderer,
            size: Size,
            focus_id: Option<Id>,
            probe_ids: &[Id],
        ) -> (Vec<Option<Rectangle>>, Vec<u8>) {
            let mut ui = app.view();
            let mut tree = Tree::new(&ui);
            let mut messages = Vec::new();
            let mut shell = iced::advanced::Shell::new(&mut messages);
            let mut clipboard = iced::advanced::clipboard::Null;
            let node = ui.as_widget_mut().layout(
                &mut tree,
                renderer,
                &layout::Limits::new(Size::ZERO, size),
            );
            let redraw = iced::Event::Window(iced::window::Event::RedrawRequested(
                std::time::Instant::now(),
            ));
            ui.as_widget_mut().update(
                &mut tree,
                &redraw,
                Layout::new(&node),
                mouse::Cursor::Unavailable,
                renderer,
                &mut clipboard,
                &mut shell,
                &Rectangle::with_size(size),
            );
            if let Some(target) = focus_id {
                let mut op = focusable::focus::<()>(target);
                {
                    let mut erased = operation::black_box(&mut op);
                    ui.as_widget_mut().operate(
                        &mut tree,
                        Layout::new(&node),
                        renderer,
                        &mut erased,
                    );
                }
            }
            let mut measured = Vec::with_capacity(probe_ids.len());
            for id in probe_ids {
                let mut op = FindBounds {
                    target: id.clone(),
                    found: None,
                };
                {
                    let mut erased = operation::black_box(&mut op);
                    ui.as_widget_mut().operate(
                        &mut tree,
                        Layout::new(&node),
                        renderer,
                        &mut erased,
                    );
                }
                measured.push(match op.finish() {
                    operation::Outcome::Some(rect) => Some(rect),
                    _ => None,
                });
            }
            iced::advanced::Renderer::reset(renderer, Rectangle::with_size(size));
            ui.as_widget().draw(
                &tree,
                renderer,
                &app.theme(),
                &RendererStyle {
                    text_color: app.style(&app.theme()).text_color,
                },
                Layout::new(&node),
                mouse::Cursor::Unavailable,
                &Rectangle::with_size(size),
            );
            let pixels = renderer.screenshot(
                Size::new(size.width as u32, size.height as u32),
                1.0,
                palette::CANVAS,
            );
            (measured, pixels)
        }

        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let mut renderer = headless_renderer();

        // Scenario: Compact 720x370 Browse gallery with light, dark, and amber SFW fixtures,
        // selected tile (#F5F4F2 border) + focused gallery (#F7B120 focus ring).
        let compact = Size::new(720.0, 370.0);
        let _ = app.update(Message::WindowResized(compact));
        let _ = app.ensure_route_loaded(Route::Home);
        let mut photos = sample_page(&["sfwl", "sfwd", "sfwa"], 1, 1, None);
        photos.data[0].dimension_x = 1080;
        photos.data[0].dimension_y = 1920;
        photos.data[0].resolution = "1080x1920".into();
        photos.data[1].dimension_x = 3840;
        photos.data[1].dimension_y = 1080;
        photos.data[1].resolution = "3840x1080".into();
        let _ = deliver_page(&mut app, GalleryKind::Home, 1, Ok(photos));
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Home,
            "sfwl",
            Ok(solid_thumb(240, 240, 236)),
        );
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Home,
            "sfwd",
            Ok(solid_thumb(18, 18, 18)),
        );
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Home,
            "sfwa",
            Ok(solid_thumb(224, 144, 32)),
        );
        app.set_gallery_selected(GalleryKind::Home, Some(0));

        let (home_bounds, home_pixels) = measure_and_render(
            &app,
            &mut renderer,
            compact,
            Some(app.home.focus_id.clone()),
            &[
                app.home.focus_id.clone(),
                app.header_ids.home.clone(),
                app.header_ids.search.clone(),
                app.header_ids.collections.clone(),
                app.header_ids.account.clone(),
                app.header_ids.settings.clone(),
            ],
        );
        if let Some(folder) = std::env::var_os("WALLORA_CAPTURE_DESIGN") {
            let folder = PathBuf::from(folder);
            let capture = |name: &str, size: Size, pixels: &[u8]| {
                image::save_buffer(
                    folder.join(name),
                    pixels,
                    size.width as u32,
                    size.height as u32,
                    image::ColorType::Rgba8,
                )
                .expect("save synthetic design fixture PNG");
            };
            capture("browse-compact.png", compact, &home_pixels);
            let wide = Size::new(1160.0, 760.0);
            let _ = app.update(Message::WindowResized(wide));
            let (_, browse) = measure_and_render(&app, &mut renderer, wide, None, &[]);
            capture("browse-wide.png", wide, &browse);
            let _ = app.update(Message::ToggleCompactMenu);
            let (_, view_options) = measure_and_render(&app, &mut renderer, wide, None, &[]);
            capture("view-options-wide.png", wide, &view_options);
            let _ = app.update(Message::DismissOverlay);
            let _ = app.update(Message::Navigate(Route::Search));
            let (_, search) = measure_and_render(&app, &mut renderer, wide, None, &[]);
            capture("search-wide.png", wide, &search);
            let _ = app.update(Message::Navigate(Route::Settings));
            for (name, size) in [
                ("settings-wide.png", Size::new(1320.0, 840.0)),
                ("settings-compact.png", compact),
            ] {
                let _ = app.update(Message::WindowResized(size));
                let (_, settings) = measure_and_render(&app, &mut renderer, size, None, &[]);
                capture(name, size, &settings);
            }
            let _ = app.update(Message::Navigate(Route::Home));
            let _ = app.update(Message::WindowResized(compact));
        }
        let gallery_rect = home_bounds[0].expect("gallery bounds");
        for (idx, label) in [
            (1, "Browse"),
            (2, "Search"),
            (3, "Collections"),
            (4, "Account"),
            (5, "Settings"),
        ] {
            let rect = home_bounds[idx].unwrap_or_else(|| panic!("missing {label} bounds"));
            assert!(
                rect.x + rect.width <= compact.width - app.layout.horizontal_gutter
                    && rect.y + rect.height <= app.layout.header_height,
                "compact header {label} overflows 720px: {rect:?}"
            );
        }
        assert!(
            gallery_rect.height >= crate::widgets::thumbnail::TILE_CARD_H,
            "gallery height at 720x370 too short for full tile row: {gallery_rect:?}"
        );
        assert!(
            gallery_rect.y + gallery_rect.height <= compact.height,
            "gallery clips outside 720x370: {gallery_rect:?}"
        );

        let has_focus_ring = home_pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] >= 245 && px[1] >= 205 && px[1] <= 225 && px[2] <= 30);
        let has_selected_tile_border = home_pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] >= 240 && px[1] >= 240 && px[2] >= 242);
        assert!(has_focus_ring, "expected #FFD60A focus ring in screenshot");
        assert!(
            has_selected_tile_border,
            "expected #F5F5F7 selected-tile border in screenshot"
        );
        let art_span = |color: [u8; 4]| {
            home_pixels
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .filter_map(|(index, pixel)| {
                    (*pixel == color).then_some(index % compact.width as usize)
                })
                .fold((usize::MAX, 0), |(left, right), x| {
                    (left.min(x), right.max(x))
                })
        };
        let portrait = art_span([240, 240, 236, 255]);
        let landscape = art_span([224, 144, 32, 255]);
        assert!(portrait.1 > portrait.0 && landscape.1 > landscape.0);
        assert!(
            portrait.0.abs_diff(landscape.0) <= 5 && portrait.1.abs_diff(landscape.1) <= 5,
            "first column aligns across rows with different source ratios: {portrait:?} vs {landscape:?}"
        );

        // Scenario: Compact 720x370 Detail view keeps Back & primary "Save original" visible above fold
        // for both Browse and long Collections back labels.
        for kind in [GalleryKind::Home, GalleryKind::Collections] {
            if kind == GalleryKind::Collections {
                let _ = app.update(Message::Navigate(Route::Collections));
            } else {
                let _ = app.update(Message::Navigate(Route::Home));
            }
            let back_route = app.route.clone();
            app.push_nav_stack(back_route);
            let w = sample_wallpaper("dt72", Purity::Sfw);
            let _ = app.open_detail(w.id.clone(), Some(w.clone()), kind);
            if let Some(detail) = &mut app.detail {
                detail.metadata = DetailMetadataState::Loaded(Box::new(w));
            }

            let (detail_bounds, detail_pixels) = measure_and_render(
                &app,
                &mut renderer,
                compact,
                Some(app.detail_save_focus_id.clone()),
                &[
                    app.detail_back_focus_id.clone(),
                    app.detail_save_focus_id.clone(),
                ],
            );
            let back_rect = detail_bounds[0].expect("Detail Back button bounds");
            let save_rect = detail_bounds[1].expect("Detail Save original button bounds");
            assert!(
                back_rect.y + back_rect.height <= 120.0
                    && back_rect.x + back_rect.width <= compact.width,
                "Detail Back button overflows compact top toolbar ({kind:?}): {back_rect:?}"
            );
            assert!(
                save_rect.y + save_rect.height <= 120.0
                    && save_rect.x + save_rect.width <= compact.width,
                "Save original clipped/hidden below fold at 720x370 ({kind:?}): {save_rect:?}"
            );
            let has_primary_cta = detail_pixels.as_chunks::<4>().0.iter().any(|px| {
                px[0] <= 15 && (100..=125).contains(&px[1]) && (208..=240).contains(&px[2])
            });
            assert!(
                has_primary_cta,
                "expected Claws-style blue Save original primary CTA in Detail screenshot ({kind:?})"
            );
        }
    }

    #[test]
    fn search_filters_draft_lifecycle_apply_clear_cancel_escape_scrim_and_isolation() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        assert!(app.update(Message::Navigate(Route::Search)).units() > 0);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&["s1"], 1, 2, None)),
        );
        let _ = app.update(Message::SearchQueryChanged("forest".to_string()));
        assert!(app.update(Message::SearchSubmit).units() > 0);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&["s2"], 1, 2, None)),
        );

        let applied_before = app.search.controller.filters().clone();
        let gen_before = app.search.controller.generation();

        // Opening Filters seeds the draft from applied values without issuing a request.
        let _ = app.update(Message::SearchToggleFiltersPanel);
        assert_eq!(app.active_overlay, Some(ActiveOverlay::SearchFilters));
        assert_eq!(
            app.search_filters_draft.as_ref().map(|d| &d.filters),
            Some(&applied_before)
        );

        // Modal pill and text edits mutate ONLY draft, never applied state or controller.
        assert_eq!(
            app.update(Message::SearchToggleCategory(Category::General))
                .units(),
            0
        );
        assert_eq!(
            app.update(Message::SearchTogglePurity(Purity::Sketchy))
                .units(),
            0
        );
        assert_eq!(
            app.update(Message::SearchSelectSorting(Sorting::Toplist))
                .units(),
            0
        );
        assert_eq!(
            app.update(Message::SearchSelectOrder(SortOrder::Asc))
                .units(),
            0
        );
        assert_eq!(
            app.update(Message::SearchSelectTopRange(TopRange::OneWeek))
                .units(),
            0
        );
        assert_eq!(
            app.update(Message::SearchAtleastChanged("2560x1440".into()))
                .units(),
            0
        );
        assert_eq!(
            app.update(Message::SearchResolutionsChanged("3840x2160".into()))
                .units(),
            0
        );
        assert_eq!(
            app.update(Message::SearchRatiosChanged("21x9".into()))
                .units(),
            0
        );
        assert_eq!(
            app.update(Message::SearchColorsChanged("#112233".into()))
                .units(),
            0
        );
        assert_eq!(app.search.controller.filters(), &applied_before);
        assert_eq!(app.search.controller.generation(), gen_before);
        assert!(app.search_atleast_input.is_empty());

        // Clear inside modal resets ONLY the draft, preserving query & applied filters.
        assert_eq!(app.update(Message::SearchClear).units(), 0);
        assert_eq!(app.active_overlay, Some(ActiveOverlay::SearchFilters));
        assert_eq!(app.search_query_input, "forest");
        assert_eq!(app.search.controller.filters(), &applied_before);
        let draft = app.search_filters_draft.as_ref().unwrap();
        assert_eq!(
            draft.filters,
            DiscoveryFilters::from_defaults(&app.session.browse_defaults())
        );
        assert!(draft.atleast_input.is_empty());
        assert!(draft.colors_input.is_empty());

        // Invalid input keeps panel open with actionable error and never alters applied state.
        let _ = app.update(Message::SearchToggleCategory(Category::Anime));
        let _ = app.update(Message::SearchAtleastChanged("not-a-dim".into()));
        let _ = app.update(Message::SearchColorsChanged("nope".into()));
        assert_eq!(app.update(Message::SearchSubmit).units(), 0);
        assert_eq!(app.active_overlay, Some(ActiveOverlay::SearchFilters));
        assert!(
            app.search_filters_draft
                .as_ref()
                .and_then(|d| d.error.as_deref())
                .is_some()
        );
        assert_eq!(app.search.controller.filters(), &applied_before);
        assert_eq!(app.search.controller.generation(), gen_before);
        assert!(app.search_filter_error.is_none());
        let _ = app.view();

        // Cancel / Escape / Close / scrim discard the entire draft including text and error.
        for dismiss_msg in [
            Message::DismissOverlay,
            Message::EscapePressed { captured: true },
            Message::SearchToggleFiltersPanel,
        ] {
            let _ = app.update(dismiss_msg);
            assert_eq!(app.active_overlay, None);
            assert!(app.search_filters_draft.is_none());
            assert_eq!(app.search.controller.filters(), &applied_before);
            assert!(app.search_atleast_input.is_empty());

            // Re-open and verify clean re-seed from applied values, then re-dirty draft.
            let _ = app.update(Message::SearchToggleFiltersPanel);
            let reseeded = app.search_filters_draft.as_ref().unwrap();
            assert_eq!(reseeded.filters, applied_before);
            assert!(reseeded.atleast_input.is_empty());
            assert!(reseeded.error.is_none());
            let _ = app.update(Message::SearchAtleastChanged("bad-again".into()));
        }
        let _ = app.update(Message::DismissOverlay);
        assert!(app.search_filters_draft.is_none());

        // Valid edits applied via Apply issue exactly ONE gallery request and clear draft.
        let _ = app.update(Message::SearchToggleFiltersPanel);
        let _ = app.update(Message::SearchToggleCategory(Category::People));
        let _ = app.update(Message::SearchTogglePurity(Purity::Sketchy));
        let _ = app.update(Message::SearchSelectSorting(Sorting::Toplist));
        let _ = app.update(Message::SearchSelectOrder(SortOrder::Asc));
        let _ = app.update(Message::SearchSelectTopRange(TopRange::ThreeDays));
        let _ = app.update(Message::SearchAtleastChanged("1920x1080".into()));
        let _ = app.update(Message::SearchResolutionsChanged("2560x1440".into()));
        let _ = app.update(Message::SearchRatiosChanged("16x9".into()));
        let _ = app.update(Message::SearchColorsChanged("#3366AA".into()));

        let apply_task = app.update(Message::SearchSubmit);
        assert!(apply_task.units() > 0);
        assert_eq!(app.search.controller.generation(), gen_before + 1);
        assert_eq!(app.active_overlay, None);
        assert!(app.search_filters_draft.is_none());
        let q = app.search.controller.query_for_page(1);
        assert_eq!(q.q.as_deref(), Some("forest"));
        assert_eq!(q.atleast, None);
        assert_eq!(q.resolutions, vec![Dimensions::new(2560, 1440)]);
        assert_eq!(q.ratios, vec![AspectRatio::new("16x9")]);
        assert_eq!(q.colors.as_deref(), Some("3366aa"));
        assert_eq!(q.sorting, Some(Sorting::Toplist));
        assert_eq!(q.order, Some(SortOrder::Asc));
        assert_eq!(q.top_range, Some(TopRange::ThreeDays));

        // Navigation, Ctrl+F, and session changes discard open drafts without leaking.
        let _ = app.update(Message::SearchToggleFiltersPanel);
        let _ = app.update(Message::SearchAtleastChanged("9999x9999".into()));
        let _ = app.update(Message::Navigate(Route::Home));
        assert!(app.search_filters_draft.is_none());
        assert_eq!(app.active_overlay, None);

        let _ = app.update(Message::Navigate(Route::Search));
        let _ = app.update(Message::SearchToggleFiltersPanel);
        let _ = app.update(Message::SearchColorsChanged("#abcdef".into()));
        let _ = app.update(Message::FocusSearchShortcut);
        assert!(app.search_filters_draft.is_none());
        assert_eq!(app.active_overlay, None);

        sign_in(&mut app, "alice");
        let _ = app.update(Message::SearchToggleFiltersPanel);
        let _ = app.update(Message::SearchColorsChanged("#123456".into()));
        let _ = app.update(Message::SwitchToGuest);
        assert!(app.search_filters_draft.is_none());
        assert_eq!(app.active_overlay, None);

        // Outside modal, wide inline category/sort continue to submit immediately.
        let gen_inline = app.search.controller.generation();
        assert!(
            app.update(Message::SearchToggleCategory(Category::General))
                .units()
                > 0
        );
        assert_eq!(app.search.controller.generation(), gen_inline + 1);
        let _ = app.update(Message::SearchSelectSorting(Sorting::Relevance));
        assert_eq!(app.search.controller.generation(), gen_inline + 1);
        assert_eq!(
            app.search.controller.effective_sorting(),
            Sorting::DateAdded
        );
        let _ = app.update(Message::SearchQueryChanged("forest".into()));
        assert!(
            app.update(Message::SearchSelectSorting(Sorting::Relevance))
                .units()
                > 0
        );
        assert_eq!(
            app.search.controller.effective_sorting(),
            Sorting::Relevance
        );
        assert_eq!(
            app.search.controller.query_for_page(1).q.as_deref(),
            Some("forest")
        );
    }

    #[test]
    fn real_widget_tree_tab_and_shift_tab_traversal_across_all_routes() {
        use iced::advanced::layout::{self, Layout};
        use iced::advanced::mouse;
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::operation::{self, focusable};
        use iced::advanced::widget::{Operation, Tree};
        use iced::keyboard::{Key, Modifiers, key::Named};
        use iced::{Event, Font, Pixels, Rectangle};

        fn headless_renderer() -> iced::Renderer {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("tokio runtime")
                .block_on(<iced::Renderer as Headless>::new(
                    Font::default(),
                    Pixels(16.0),
                    Some("tiny-skia"),
                ))
                .expect("tiny-skia")
        }

        fn run_op<T: Send + 'static>(
            app: &WalloraApp,
            tree: &mut Tree,
            renderer: &iced::Renderer,
            bounds: Size,
            op: impl Operation<T> + 'static,
        ) -> Option<T> {
            let mut ui = app.view();
            tree.diff(&ui);
            let mut current: Box<dyn Operation<T>> = Box::new(op);
            loop {
                let node = ui.as_widget_mut().layout(
                    tree,
                    renderer,
                    &layout::Limits::new(Size::ZERO, bounds),
                );
                {
                    let mut erased = operation::black_box(current.as_mut());
                    ui.as_widget_mut()
                        .operate(tree, Layout::new(&node), renderer, &mut erased);
                }
                match current.finish() {
                    operation::Outcome::None => return None,
                    operation::Outcome::Some(v) => return Some(v),
                    operation::Outcome::Chain(next) => current = next,
                }
            }
        }

        fn send_key(
            app: &WalloraApp,
            tree: &mut Tree,
            renderer: &iced::Renderer,
            bounds: Size,
            key: Key,
            modifiers: Modifiers,
            text: Option<&str>,
        ) -> (Vec<Message>, bool) {
            let mut ui = app.view();
            tree.diff(&ui);
            let node =
                ui.as_widget_mut()
                    .layout(tree, renderer, &layout::Limits::new(Size::ZERO, bounds));
            let mut messages = Vec::new();
            let mut shell = iced::advanced::Shell::new(&mut messages);
            let mut clipboard = iced::advanced::clipboard::Null;
            let event = Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key: key.clone(),
                modified_key: key,
                physical_key: iced::keyboard::key::Physical::Unidentified(
                    iced::keyboard::key::NativeCode::Unidentified,
                ),
                location: iced::keyboard::Location::Standard,
                modifiers,
                text: text.map(Into::into),
                repeat: false,
            });
            ui.as_widget_mut().update(
                tree,
                &event,
                Layout::new(&node),
                mouse::Cursor::Unavailable,
                renderer,
                &mut clipboard,
                &mut shell,
                &Rectangle::with_size(bounds),
            );
            let captured = shell.is_event_captured();
            (messages, captured)
        }

        fn step_tab(
            app: &WalloraApp,
            tree: &mut Tree,
            renderer: &iced::Renderer,
            bounds: Size,
            reverse: bool,
        ) -> Option<Id> {
            let modifiers = if reverse {
                Modifiers::SHIFT
            } else {
                Modifiers::empty()
            };
            let tab_event = Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key: Key::Named(Named::Tab),
                modified_key: Key::Named(Named::Tab),
                physical_key: iced::keyboard::key::Physical::Code(iced::keyboard::key::Code::Tab),
                location: iced::keyboard::Location::Standard,
                modifiers,
                text: None,
                repeat: false,
            });
            let msg = app_keyboard_event(
                tab_event,
                iced::event::Status::Ignored,
                iced::window::Id::unique(),
            )
            .expect("Tab maps to focus traversal");
            match msg {
                Message::FocusNext => {
                    run_op(app, tree, renderer, bounds, focusable::focus_next::<()>())
                }
                Message::FocusPrevious => run_op(
                    app,
                    tree,
                    renderer,
                    bounds,
                    focusable::focus_previous::<()>(),
                ),
                _ => panic!("unexpected tab message"),
            };
            run_op(
                app,
                tree,
                renderer,
                bounds,
                crate::widgets::focus::reveal_focused::<()>(),
            );
            run_op(app, tree, renderer, bounds, focusable::find_focused())
        }

        fn collect_tab_order(app: &WalloraApp, renderer: &iced::Renderer, bounds: Size) -> Vec<Id> {
            let mut tree = Tree::new(app.view());
            let mut forward = Vec::new();
            while let Some(id) = step_tab(app, &mut tree, renderer, bounds, false) {
                if forward.first() == Some(&id) {
                    break;
                }
                if forward.contains(&id) {
                    break;
                }
                forward.push(id);
                assert!(forward.len() < 120, "unexpectedly long focus cycle");
            }
            // Verify reverse Shift+Tab walks backward through the exact same sequence.
            let mut backward = Vec::new();
            for _ in 0..forward.len() {
                if let Some(id) = step_tab(app, &mut tree, renderer, bounds, true) {
                    backward.push(id);
                }
            }
            if !forward.is_empty() {
                let expected_rev: Vec<Id> = forward.iter().rev().cloned().collect();
                assert_eq!(backward, expected_rev, "Shift+Tab must mirror forward Tab");
            }
            // The traffic lights are always the first three stops (close, minimize, maximize);
            // the page-specific assertions below only describe what follows them.
            let caption = ["window-close", "window-minimize", "window-maximize"];
            let lead: Vec<Id> = caption.iter().map(|name| Id::new(name)).collect();
            if forward.len() >= lead.len() && forward[..lead.len()] == lead[..] {
                forward.drain(..lead.len());
            }
            forward
        }

        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let renderer = headless_renderer();
        let wide = Size::new(1280.0, 800.0);
        let _ = app.update(Message::WindowResized(wide));

        // 1. Search (wide) visits header, query, Search, Clear, Filters, inline category & sort, gallery!
        let _ = app.update(Message::Navigate(Route::Search));
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&["s1", "s2", "s3"], 1, 1, None)),
        );
        let search_order = collect_tab_order(&app, &renderer, wide);
        assert_eq!(
            search_order,
            vec![
                app.header_ids.sidebar_toggle.clone(),
                app.header_ids.spotlight_button.clone(),
                app.header_ids.compact_menu_button.clone(),
                app.header_ids.home.clone(),
                app.header_ids.search.clone(),
                app.header_ids.collections.clone(),
                app.header_ids.wallhaven_hub_button.clone(),
                app.header_ids.account.clone(),
                app.header_ids.settings.clone(),
                app.search_input_ids.query.clone(),
                app.search_button_id.clone(),
                app.search_clear_button_id.clone(),
                app.search_filters_button_id.clone(),
                Id::new("search-inline-cat-general"),
                Id::new("search-inline-cat-anime"),
                Id::new("search-inline-cat-people"),
                Id::new("search-inline-sort-latest"),
                Id::new("search-inline-sort-relevance"),
                Id::new("search-inline-sort-toplist"),
                Id::new("search-inline-sort-random"),
                app.search.focus_id.clone(),
            ]
        );

        // Text editing on query preserves Space without triggering buttons; Enter on inline pill activates once.
        let mut search_tree = Tree::new(app.view());
        run_op(
            &app,
            &mut search_tree,
            &renderer,
            wide,
            focusable::focus::<()>(app.search_input_ids.query.clone()),
        );
        let (typed_msgs, _) = send_key(
            &app,
            &mut search_tree,
            &renderer,
            wide,
            Key::Named(Named::Space),
            Modifiers::empty(),
            Some(" "),
        );
        assert_eq!(typed_msgs.len(), 1);
        assert!(matches!(&typed_msgs[0], Message::SearchQueryChanged(s) if s == " "));

        run_op(
            &app,
            &mut search_tree,
            &renderer,
            wide,
            focusable::focus::<()>(Id::new("search-inline-cat-anime")),
        );
        let (pill_msgs, captured) = send_key(
            &app,
            &mut search_tree,
            &renderer,
            wide,
            Key::Named(Named::Space),
            Modifiers::empty(),
            Some(" "),
        );
        assert!(captured);
        assert_eq!(pill_msgs.len(), 1);
        assert!(matches!(
            pill_msgs[0],
            Message::SearchToggleCategory(Category::Anime)
        ));

        // 2. Search Filters overlay isolates background and traverses modal controls forward & backward.
        let _ = app.update(Message::SearchToggleFiltersPanel);
        let _ = app.update(Message::SearchSelectSorting(Sorting::Toplist));
        let modal_order = collect_tab_order(&app, &renderer, wide);
        assert!(modal_order.contains(&app.search_filters_close_focus_id));
        assert!(modal_order.contains(&Id::new("search-modal-cat-general")));
        assert!(modal_order.contains(&Id::new("search-modal-purity-sfw")));
        assert!(modal_order.contains(&Id::new("search-modal-sort-toplist")));
        assert!(modal_order.contains(&Id::new("search-modal-order-asc")));
        assert!(modal_order.contains(&Id::new("search-modal-range-1M")));
        assert!(modal_order.contains(&app.search_input_ids.atleast));
        assert!(modal_order.contains(&app.search_input_ids.resolutions));
        assert!(modal_order.contains(&app.search_input_ids.ratios));
        assert!(modal_order.contains(&app.search_input_ids.colors));
        assert!(modal_order.contains(&Id::new("search-modal-ai-handoff")));
        assert!(modal_order.contains(&app.search_filters_apply_focus_id));
        assert!(modal_order.contains(&app.search_filters_clear_focus_id));
        assert!(modal_order.contains(&app.search_filters_cancel_focus_id));
        assert!(!modal_order.contains(&app.header_ids.home));
        let _ = app.update(Message::DismissOverlay);

        // 3. Search empty & error paths expose Refresh, Clear filters, Retry, Open Account, Similarity hand-off.
        let _ = app.update(Message::SearchQueryChanged("nomatch".into()));
        let _ = app.update(Message::SearchSubmit);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&[], 1, 1, None)),
        );
        assert_eq!(*app.search.controller.status(), DiscoveryStatus::Empty);
        let empty_order = collect_tab_order(&app, &renderer, wide);
        assert!(empty_order.contains(&Id::from("gallery-Search-empty-refresh")));
        assert!(
            !empty_order.contains(&app.search_clear_filters_focus_id),
            "default filters have nothing to clear"
        );
        let _ = app.update(Message::SearchToggleCategory(Category::Anime));
        let _ = app.update(Message::SearchSubmit);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&[], 1, 1, None)),
        );
        assert_eq!(*app.search.controller.status(), DiscoveryStatus::Empty);
        let empty_order = collect_tab_order(&app, &renderer, wide);
        assert!(empty_order.contains(&app.search_clear_filters_focus_id));

        let _ = app.update(Message::DetailMoreLikeThis(WallpaperId::new("sim9")));
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Err(ProviderError::Forbidden),
        );
        let err_order = collect_tab_order(&app, &renderer, wide);
        assert!(err_order.contains(&app.search.retry_focus_id));
        assert!(err_order.contains(&Id::from("gallery-Search-similar-handoff")));

        // 4. Browse (Home) includes tabs, Refresh, Toplist range, gallery, and On Wallhaven cards.
        let _ = app.update(Message::Navigate(Route::Home));
        let _ = app.update(Message::HomeSelectToplist);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["h1", "h2"], 1, 1, None)),
        );
        let _ = app.update(Message::HomeToggleSiteGaps);
        let home_order = collect_tab_order(&app, &renderer, wide);
        assert!(home_order.contains(&Id::new("home-tab-latest")));
        assert!(home_order.contains(&Id::new("home-tab-toplist")));
        assert!(home_order.contains(&Id::new("home-range-1M")));
        assert!(home_order.contains(&Id::new("home-refresh")));
        assert!(home_order.contains(&app.home.focus_id));
        assert!(home_order.contains(&Id::new("home-site-gaps-toggle")));
        assert!(home_order.contains(&Id::new("home-site-gap-hot")));

        // 5. Detail traverses Back, Refresh, Save, More like this, Copy, Favorite, Uploader, Tags, Website tools,
        //    and Save focus/return restores Save button focus after cancel or completion.
        let mut detail_w = sample_detail_wallpaper("dt1", Purity::Sfw);
        detail_w.short_url = Some("https://whvn.cc/dt1".to_string());
        let _ = app.open_detail(
            detail_w.id.clone(),
            Some(detail_w.clone()),
            GalleryKind::Home,
        );
        if let Some(detail) = &mut app.detail {
            detail.metadata = DetailMetadataState::Loaded(Box::new(detail_w.clone()));
            detail.preview = DetailPreviewState::Failed {
                message: "boom".into(),
            };
        }
        let detail_order = collect_tab_order(&app, &renderer, wide);
        assert!(detail_order.contains(&app.detail_back_focus_id));
        assert!(detail_order.contains(&Id::new("detail-refresh")));
        assert!(detail_order.contains(&Id::new("detail-preview-retry")));
        assert!(detail_order.contains(&app.detail_save_focus_id));
        assert!(detail_order.contains(&Id::new("detail-more-like-this")));
        assert!(detail_order.contains(&Id::new("detail-copy-page")));
        assert!(detail_order.contains(&Id::new("detail-copy-original")));
        assert!(detail_order.contains(&Id::new("detail-copy-short")));
        assert!(detail_order.contains(&Id::new("detail-favorite-handoff")));
        assert!(detail_order.contains(&Id::new("detail-uploader")));
        assert!(detail_order.contains(&Id::new("detail-tag-42")));
        assert!(detail_order.contains(&Id::new("detail-tag-moderation-handoff")));
        assert!(detail_order.contains(&Id::new("detail-handoff-crop")));
        assert!(detail_order.contains(&Id::new("detail-handoff-similar")));

        assert!(app.update(Message::DetailDownloadOriginal).units() > 0);
        let scope = app.session.scope();
        let op_id = match &app.detail.as_ref().unwrap().download {
            DetailDownloadState::PickingLocation { op_id, .. } => *op_id,
            _ => panic!("expected PickingLocation"),
        };
        let save_return_task = app.update(Message::DetailSavePathPicked {
            op_id,
            scope,
            id: WallpaperId::new("dt1"),
            path: None,
        });
        assert!(save_return_task.units() > 0);

        // Detail metadata error card exposes Retry + Open Account for guests, and active download
        // exposes Cancel and returns focus to Save original when cancelled or finished.
        if let Some(detail) = &mut app.detail {
            detail.metadata = DetailMetadataState::Failed {
                summary: Some(detail_w.clone()),
                error: ProviderError::Unauthorized,
            };
        }
        let detail_err_order = collect_tab_order(&app, &renderer, wide);
        assert!(detail_err_order.contains(&Id::new("detail-metadata-retry")));
        assert!(detail_err_order.contains(&Id::new("detail-metadata-open-account")));

        if let Some(detail) = &mut app.detail {
            let (tx, _rx) = tokio::sync::oneshot::channel::<()>();
            let cancel_token = CancelToken::new();
            let dl_task = Task::perform(
                async move {
                    let _ = tx;
                },
                |_| Message::DetailCancelDownload,
            );
            let (_, handle) = dl_task.abortable();
            detail.metadata = DetailMetadataState::Loaded(Box::new(detail_w));
            detail.download = DetailDownloadState::Downloading {
                op_id: 999,
                scope: app.session.scope(),
                target: std::path::PathBuf::from("wall.png"),
                bytes_written: 100,
                total_bytes: Some(200),
                cancel: cancel_token,
                handle: handle.abort_on_drop(),
            };
        }
        let detail_dl_order = collect_tab_order(&app, &renderer, wide);
        assert!(detail_dl_order.contains(&Id::new("detail-cancel-download")));
        assert!(!detail_dl_order.contains(&app.detail_save_focus_id));
        let cancel_task = app.update(Message::DetailCancelDownload);
        assert!(cancel_task.units() > 0);
        let detail_after_cancel_order = collect_tab_order(&app, &renderer, wide);
        assert!(detail_after_cancel_order.contains(&app.detail_save_focus_id));

        // 6. Collections, Tag, Uploader, Account, Settings all have full Tab/Shift+Tab traversal.
        let _ = app.update(Message::Navigate(Route::Collections));
        let _ = app.update(Message::CollectionsUsernameChanged("curator".into()));
        let _ = app.update(Message::CollectionsLoadUser);
        let _ = deliver_collection_list(
            &mut app,
            "curator",
            Ok(vec![CollectionSummary {
                id: 77,
                label: "Nature".into(),
                views: 5,
                public: true,
                count: 2,
            }]),
        );
        let _ = app.update(Message::CollectionsSelectUserCollection(77));
        let _ = deliver_collection_items(&mut app, 1, Ok(sample_page(&["c1"], 1, 1, None)));
        let collections_order = collect_tab_order(&app, &renderer, wide);
        assert!(collections_order.contains(&Id::new("collections-signed-out-account")));
        assert!(collections_order.contains(&app.collections_username_input_id));
        assert!(collections_order.contains(&Id::new("collections-load-user")));
        assert!(collections_order.contains(&Id::new("collections-user-item-77")));
        assert!(collections_order.contains(&Id::new("collections-manage-handoff")));
        assert!(collections_order.contains(&Id::new("collections-main-refresh")));
        assert!(collections_order.contains(&Id::new("collections-purity-sfw")));
        assert!(collections_order.contains(&app.collections.focus_id));

        let _ = app.open_tag_route(42, Some("mountains".into()));
        let _ = deliver_tag_page(&mut app, 1, Ok(sample_page(&["t1"], 1, 1, None)));
        let tag_order = collect_tab_order(&app, &renderer, wide);
        assert!(tag_order.contains(&Id::new("tag-back")));
        assert!(tag_order.contains(&Id::new("tag-search-this-tag")));
        assert!(tag_order.contains(&Id::new("tag-refresh")));
        assert!(tag_order.contains(&Id::new("tag-directory-handoff")));
        assert!(tag_order.contains(&Id::new("tag-filter-purity-sfw")));
        assert!(tag_order.contains(&Id::new("tag-filter-sort-toplist")));
        assert!(tag_order.contains(&app.tag.focus_id));

        let _ = app.open_uploader_route("alice");
        let _ = deliver_uploader_page(&mut app, 1, Ok(sample_page(&["u1"], 1, 1, None)));
        let uploader_order = collect_tab_order(&app, &renderer, wide);
        assert!(uploader_order.contains(&Id::new("uploader-back")));
        assert!(uploader_order.contains(&Id::new("uploader-view-public-collections")));
        assert!(uploader_order.contains(&Id::new("uploader-search-uploads")));
        assert!(uploader_order.contains(&Id::new("uploader-refresh")));
        assert!(uploader_order.contains(&Id::new("uploader-profile-handoff")));
        assert!(uploader_order.contains(&Id::new("uploader-filter-sort-views")));
        assert!(uploader_order.contains(&app.uploader.focus_id));

        let _ = app.update(Message::Navigate(Route::Account));
        let account_guest_order = collect_tab_order(&app, &renderer, wide);
        assert!(account_guest_order.contains(&Id::new("account-username-input")));
        assert!(account_guest_order.contains(&Id::new("account-api-key-input")));
        assert!(account_guest_order.contains(&Id::new("account-sign-in")));

        sign_in(&mut app, "alice");
        let account_signed_in_order = collect_tab_order(&app, &renderer, wide);
        assert!(account_signed_in_order.contains(&Id::new("account-refresh-verify")));
        assert!(account_signed_in_order.contains(&Id::new("account-switch-to-guest")));
        assert!(account_signed_in_order.contains(&Id::new("account-sign-out")));
        assert!(account_signed_in_order.contains(&Id::new("account-open-collections")));

        let _ = app.update(Message::Navigate(Route::Settings));
        let _ = app.update(Message::ProxyModeSelected(ProxyModeChoice::Manual));
        let settings_order = collect_tab_order(&app, &renderer, wide);
        assert!(settings_order.contains(&Id::new("settings-open-upstream")));
        assert!(settings_order.contains(&Id::new("settings-proxy-system")));
        assert!(settings_order.contains(&Id::new("settings-proxy-manual")));
        assert!(settings_order.contains(&Id::new("settings-proxy-url-input")));
        assert!(settings_order.contains(&Id::new("settings-apply-proxy")));
        assert!(settings_order.contains(&Id::new("settings-cache-cap-input")));
        assert!(settings_order.contains(&Id::new("settings-apply-cache-cap")));

        struct FocusVisibility {
            target: Id,
            viewport: Option<(Rectangle, iced::Vector)>,
            bounds: Option<Rectangle>,
        }
        impl Operation<bool> for FocusVisibility {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<bool>)) {
                visit(self);
            }

            fn scrollable(
                &mut self,
                _id: Option<&Id>,
                bounds: Rectangle,
                _content_bounds: Rectangle,
                translation: iced::Vector,
                _state: &mut dyn operation::Scrollable,
            ) {
                self.viewport = Some((bounds, translation));
            }

            fn focusable(
                &mut self,
                id: Option<&Id>,
                bounds: Rectangle,
                state: &mut dyn operation::Focusable,
            ) {
                if id == Some(&self.target) && state.is_focused() {
                    self.bounds = Some(bounds);
                }
            }

            fn finish(&self) -> operation::Outcome<bool> {
                let (Some((viewport, translation)), Some(bounds)) = (self.viewport, self.bounds)
                else {
                    return operation::Outcome::None;
                };
                let top = bounds.y - translation.y;
                operation::Outcome::Some(
                    top >= viewport.y && top + bounds.height <= viewport.y + viewport.height,
                )
            }
        }

        let compact = Size::new(720.0, 370.0);
        let _ = app.update(Message::WindowResized(compact));
        let compact_settings_order = collect_tab_order(&app, &renderer, compact);
        let mut settings_tree = Tree::new(app.view());
        let target = Id::new("settings-apply-cache-cap");
        let count = compact_settings_order
            .iter()
            .position(|id| id == &target)
            .expect("cache action is in the compact tab order");
        // The traffic lights are the first three stops and are not in the order above.
        for _ in 0..=count + 3 {
            step_tab(&app, &mut settings_tree, &renderer, compact, false);
        }
        assert_eq!(
            run_op(
                &app,
                &mut settings_tree,
                &renderer,
                compact,
                FocusVisibility {
                    target,
                    viewport: None,
                    bounds: None,
                },
            ),
            Some(true),
            "Tab must reveal the focused control within its clipped Settings pane",
        );

        let short = Size::new(425.0, 240.0);
        let _ = app.update(Message::WindowResized(short));
        let _ = app.update(Message::OpenSpotlight);
        let mut spotlight_tree = Tree::new(app.view());
        let target = Id::new("spotlight-go-settings");
        let order = collect_tab_order(&app, &renderer, short);
        let index = order.iter().position(|id| id == &target).unwrap();
        for _ in 0..=index {
            step_tab(&app, &mut spotlight_tree, &renderer, short, false);
        }
        assert_eq!(
            run_op(
                &app,
                &mut spotlight_tree,
                &renderer,
                short,
                FocusVisibility {
                    target,
                    viewport: None,
                    bounds: None,
                }
            ),
            Some(true),
            "Tab must reveal the final Spotlight action in a short window",
        );
    }

    #[test]
    fn compact_navigation_geometry_with_long_username_and_overflow_menu() {
        use iced::advanced::layout::{self, Layout};
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::operation::{self, Focusable};
        use iced::advanced::widget::{Operation, Tree};
        use iced::{Font, Pixels, Rectangle};

        struct FindBounds {
            target: Id,
            found: Option<Rectangle>,
        }

        impl Operation<Rectangle> for FindBounds {
            fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Rectangle>)) {
                operate(self);
            }

            fn focusable(
                &mut self,
                id: Option<&Id>,
                bounds: Rectangle,
                _state: &mut dyn Focusable,
            ) {
                if id == Some(&self.target) {
                    self.found = Some(bounds);
                }
            }

            fn finish(&self) -> operation::Outcome<Rectangle> {
                match self.found {
                    Some(bounds) => operation::Outcome::Some(bounds),
                    None => operation::Outcome::None,
                }
            }
        }

        let renderer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime")
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .expect("tiny-skia");

        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let long_username = "extremely_long_wallhaven_username_that_must_ellipsize_cleanly";
        sign_in(&mut app, long_username);

        let measure_id = |app: &WalloraApp, size: Size, target: Id| -> Option<Rectangle> {
            let mut ui = app.view();
            let mut tree = Tree::new(&ui);
            let node = ui.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, size),
            );
            let mut op = FindBounds {
                target,
                found: None,
            };
            {
                let mut erased = operation::black_box(&mut op);
                ui.as_widget_mut()
                    .operate(&mut tree, Layout::new(&node), &renderer, &mut erased);
            }
            match op.finish() {
                operation::Outcome::Some(rect) => Some(rect),
                _ => None,
            }
        };

        for width in [640.0_f32, 720.0, 760.0, 1040.0, 1280.0] {
            let size = Size::new(width, 400.0);
            let _ = app.update(Message::WindowResized(size));
            let gutter = app.layout.horizontal_gutter;
            let header_h = app.layout.header_height;

            let rects: Vec<(&str, Rectangle)> = [
                ("Browse", app.header_ids.home.clone()),
                ("Search", app.header_ids.search.clone()),
                ("Collections", app.header_ids.collections.clone()),
                ("Account", app.header_ids.account.clone()),
                ("Settings", app.header_ids.settings.clone()),
            ]
            .into_iter()
            .map(|(label, id)| {
                let rect = measure_id(&app, size, id)
                    .unwrap_or_else(|| panic!("{label} missing at width {width}"));
                (label, rect)
            })
            .collect();

            if app.layout.sidebar_visible {
                for pair in rects.windows(2) {
                    let (prev_label, prev) = pair[0];
                    let (next_label, next) = pair[1];
                    assert!(
                        prev.y + prev.height <= next.y + 0.5,
                        "{prev_label} overlaps {next_label} in sidebar at width {width}: {prev:?} vs {next:?}"
                    );
                }
                for (label, rect) in &rects {
                    assert!(
                        rect.x >= 0.0 && rect.x + rect.width <= SIDEBAR_WIDTH + 0.5,
                        "{label} exceeded sidebar width at {width}: {rect:?}"
                    );
                }
            } else {
                let first_y = rects[0].1.y;
                for pair in rects.windows(2) {
                    let (prev_label, prev) = pair[0];
                    let (next_label, next) = pair[1];
                    assert!(
                        prev.x + prev.width <= next.x + 0.5,
                        "{prev_label} overlaps {next_label} at width {width}: {prev:?} vs {next:?}"
                    );
                    assert!(
                        (next.y - first_y).abs() < 1.0,
                        "{next_label} wrapped to a second row at width {width}: {next:?}"
                    );
                }
                for (label, rect) in &rects {
                    assert!(
                        rect.x >= gutter - 0.5
                            && rect.x + rect.width <= width - gutter + 0.5
                            && rect.y + rect.height <= header_h + 0.5,
                        "{label} exceeded header budget at width {width}: {rect:?} (gutter={gutter}, header_h={header_h})"
                    );
                }
                let account_rect = rects[3].1;
                assert!(
                    account_rect.width < 220.0,
                    "long username expanded Account button too far at {width}: {account_rect:?}"
                );
            }
        }

        // Check the longest signed-in caption and compact controls at the minimum logical
        // viewport, with the traffic lights consuming space too.
        let narrow = Size::new(480.0, 247.0);
        let _ = app.update(Message::WindowResized(narrow));
        assert!(app.layout.show_settings_in_menu());
        for (label, id) in [
            ("Browse", app.header_ids.home.clone()),
            ("Search", app.header_ids.search.clone()),
            ("Collections", app.header_ids.collections.clone()),
            ("Account", app.header_ids.account.clone()),
            ("Quick search", app.header_ids.spotlight_button.clone()),
            ("View", app.header_ids.compact_menu_button.clone()),
        ] {
            let rect = measure_id(&app, narrow, id)
                .unwrap_or_else(|| panic!("{label} missing in narrow header"));
            assert!(
                rect.x + rect.width <= narrow.width - app.layout.horizontal_gutter + 0.5,
                "{label} overflows narrow header: {rect:?}"
            );
        }
        assert!(measure_id(&app, narrow, app.header_ids.settings.clone()).is_none());
        let trigger = measure_id(&app, narrow, app.header_ids.compact_menu_button.clone()).unwrap();

        let _ = app.update(Message::ToggleCompactMenu);
        let close = measure_id(&app, narrow, app.header_ids.compact_menu_close.clone()).unwrap();
        assert!(
            close.y >= app.layout.header_height
                && close.x + close.width <= trigger.x + trigger.width
        );
        assert_eq!(app.active_overlay, Some(ActiveOverlay::CompactMenu));
        assert!(measure_id(&app, narrow, app.header_ids.compact_menu_settings.clone()).is_some());
        let _ = app.update(Message::EscapePressed { captured: false });
        assert_eq!(app.active_overlay, None);
    }

    #[test]
    fn renew_audit_settings_controls_register_keyboard_focus() {
        use iced::advanced::layout::{self, Layout};
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::operation::{self, Focusable};
        use iced::advanced::widget::{Operation, Tree};
        use iced::{Font, Pixels, Rectangle};

        #[derive(Default)]
        struct Ids(Vec<Id>);
        impl Operation for Ids {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
                visit(self);
            }

            fn focusable(
                &mut self,
                id: Option<&Id>,
                _bounds: Rectangle,
                _state: &mut dyn Focusable,
            ) {
                self.0.extend(id.cloned());
            }
        }

        let renderer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::Navigate(Route::Settings));
        let size = Size::new(425.0, 280.0);
        let _ = app.update(Message::WindowResized(size));
        let mut ui = app.view();
        let mut tree = Tree::new(&ui);
        let node =
            ui.as_widget_mut()
                .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
        let mut ids = Ids::default();
        ui.as_widget_mut().operate(
            &mut tree,
            Layout::new(&node),
            &renderer,
            &mut operation::black_box(&mut ids),
        );
        for id in [
            "settings-ui-scale",
            "settings-motion-toggle",
            "settings-always-show-meta",
        ] {
            assert!(
                ids.0.contains(&Id::new(id)),
                "missing keyboard control {id}"
            );
        }
    }

    #[test]
    fn renew_review_caption_controls_are_visible_and_tab_activatable_at_all_widths() {
        use iced::advanced::layout::{self, Layout};
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::operation::{self, Focusable};
        use iced::advanced::widget::{Operation, Tree};
        use iced::keyboard::{Key, Modifiers, key::Named};
        use iced::{Event, Font, Pixels, Rectangle};

        #[derive(Default)]
        struct Focused(Option<(Id, Rectangle)>);
        impl Operation for Focused {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
                visit(self);
            }

            fn focusable(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
                if state.is_focused() {
                    self.0 = id.cloned().map(|id| (id, bounds));
                }
            }
        }

        let renderer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        for width in [425.0, 520.0, 600.0, 760.0, 1280.0] {
            let size = Size::new(width, 360.0);
            let _ = app.update(Message::WindowResized(size));
            let mut ui = app.view();
            let mut tree = Tree::new(&ui);
            let node = ui.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, size),
            );
            for (name, expected) in [
                ("window-close", Message::WindowCloseRequested),
                ("window-minimize", Message::WindowMinimizeRequested),
                ("window-maximize", Message::WindowToggleMaximizeRequested),
            ] {
                let mut next = operation::focusable::focus_next();
                ui.as_widget_mut()
                    .operate(&mut tree, Layout::new(&node), &renderer, &mut next);
                if let operation::Outcome::Chain(mut apply) = next.finish() {
                    ui.as_widget_mut().operate(
                        &mut tree,
                        Layout::new(&node),
                        &renderer,
                        apply.as_mut(),
                    );
                }
                let mut focused = Focused::default();
                ui.as_widget_mut()
                    .operate(&mut tree, Layout::new(&node), &renderer, &mut focused);
                let (id, bounds) = focused.0.expect("Tab should focus a caption control");
                assert_eq!(id, Id::new(name), "width {width}");
                assert!(
                    bounds.x >= 5.0 && bounds.y >= 5.0 && bounds.x + bounds.width <= width - 5.0
                );
                // Contiguous full-pitch targets with full caption height.
                assert!(
                    bounds.width >= crate::widgets::apple_chrome::TRAFFIC_DOT_PITCH
                        && bounds.height >= CAPTION_TARGET_SIZE,
                    "{bounds:?}"
                );
                // Native geometry in every placement: discs are centred in their bar and the
                // first disc's left edge sits at the native inset for that bar height, then a
                // 23 px centre pitch.
                let slot = match name {
                    "window-close" => 0.0,
                    "window-minimize" => 1.0,
                    _ => 2.0,
                };
                let bar_height = 2.0 * (bounds.y + bounds.height / 2.0);
                let bar = [40.0, 42.0, 45.0, 49.0, UNIFIED_TITLEBAR_HEIGHT]
                    .into_iter()
                    .find(|bar| (bar_height - bar).abs() < 1.0)
                    .unwrap_or_else(|| panic!("unexpected bar height {bar_height}: {bounds:?}"));
                let dot_left = bounds.x
                    + (bounds.width - crate::widgets::apple_chrome::TRAFFIC_DOT_SIZE) / 2.0;
                assert!(
                    (dot_left
                        - (crate::widgets::apple_chrome::traffic_leading_inset(bar)
                            + slot * crate::widgets::apple_chrome::TRAFFIC_DOT_PITCH))
                        .abs()
                        < 0.5,
                    "{name} at width {width}: {bounds:?} bar {bar}"
                );

                let key = Key::Named(Named::Enter);
                let mut messages = Vec::new();
                let mut shell = iced::advanced::Shell::new(&mut messages);
                ui.as_widget_mut().update(
                    &mut tree,
                    &Event::Keyboard(iced::keyboard::Event::KeyPressed {
                        key: key.clone(),
                        modified_key: key,
                        physical_key: iced::keyboard::key::Physical::Code(
                            iced::keyboard::key::Code::Enter,
                        ),
                        location: iced::keyboard::Location::Standard,
                        modifiers: Modifiers::empty(),
                        text: None,
                        repeat: false,
                    }),
                    Layout::new(&node),
                    iced::mouse::Cursor::Unavailable,
                    &renderer,
                    &mut iced::advanced::clipboard::Null,
                    &mut shell,
                    &Rectangle::with_size(size),
                );
                assert!(shell.is_event_captured());
                assert_eq!(messages.len(), 1);
                assert_eq!(
                    std::mem::discriminant(&messages[0]),
                    std::mem::discriminant(&expected)
                );
            }
        }
    }

    struct ResizeViewport {
        id: Option<Id>,
        scroll_to: Option<f32>,
        offset: Option<f32>,
    }

    impl iced::advanced::widget::Operation for ResizeViewport {
        fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
            visit(self);
        }

        fn scrollable(
            &mut self,
            id: Option<&Id>,
            _: iced::Rectangle,
            _: iced::Rectangle,
            translation: iced::Vector,
            state: &mut dyn iced::advanced::widget::operation::Scrollable,
        ) {
            if self.offset.is_none() && id == self.id.as_ref() {
                self.offset = Some(translation.y);
                if let Some(y) = self.scroll_to {
                    state.scroll_to(AbsoluteOffset {
                        x: None,
                        y: Some(y),
                    });
                }
            }
        }
    }

    struct ResizeHarness {
        tree: iced::advanced::widget::Tree,
        renderer: iced::Renderer,
        viewport: Option<Id>,
        focus: Id,
    }

    impl ResizeHarness {
        fn new(app: &WalloraApp, viewport: Option<Id>, focus: Id) -> Self {
            use iced::advanced::renderer::Headless;

            Self {
                tree: iced::advanced::widget::Tree::new(app.view()),
                renderer: tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(<iced::Renderer as Headless>::new(
                        iced::Font::default(),
                        iced::Pixels(16.0),
                        Some("tiny-skia"),
                    ))
                    .unwrap(),
                viewport,
                focus,
            }
        }

        fn operate<T: Send + 'static>(
            &mut self,
            app: &WalloraApp,
            op: &mut impl iced::advanced::widget::Operation<T>,
        ) {
            use iced::advanced::layout::{Layout, Limits};

            let size = Size::new(app.layout.window_width, app.layout.window_height);
            let mut view = app.view();
            self.tree.diff(&view);
            let widget = view.as_widget_mut();
            let node = widget.layout(
                &mut self.tree,
                &self.renderer,
                &Limits::new(Size::ZERO, size),
            );
            widget.operate(
                &mut self.tree,
                Layout::new(&node),
                &self.renderer,
                &mut iced::advanced::widget::operation::black_box(op),
            );
        }

        fn set_state(&mut self, app: &WalloraApp, offset: f32) {
            use iced::advanced::widget::operation::focusable;

            self.operate(app, &mut focusable::focus::<()>(self.focus.clone()));
            self.operate(
                app,
                &mut ResizeViewport {
                    id: self.viewport.clone(),
                    scroll_to: Some(offset),
                    offset: None,
                },
            );
        }

        fn focused_ids(&mut self, app: &WalloraApp) -> Vec<Id> {
            use iced::advanced::widget::operation::Focusable;

            #[derive(Default)]
            struct FocusOwners(Vec<Id>);

            impl iced::advanced::widget::Operation for FocusOwners {
                fn traverse(
                    &mut self,
                    visit: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
                ) {
                    visit(self);
                }

                fn focusable(
                    &mut self,
                    id: Option<&Id>,
                    _: iced::Rectangle,
                    state: &mut dyn Focusable,
                ) {
                    if state.is_focused() {
                        self.0
                            .push(id.expect("focused controls have stable IDs").clone());
                    }
                }
            }

            let mut owners = FocusOwners::default();
            self.operate(app, &mut owners);
            owners.0
        }

        fn assert_state(&mut self, app: &WalloraApp, offset: f32) {
            use iced::advanced::widget::operation::focusable;
            use iced::advanced::widget::{Operation, operation::Outcome};

            let mut viewport = ResizeViewport {
                id: self.viewport.clone(),
                scroll_to: None,
                offset: None,
            };
            self.operate(app, &mut viewport);
            let mut focus = focusable::find_focused();
            self.operate(app, &mut focus);
            let focused = match focus.finish() {
                Outcome::Some(id) => Some(id),
                _ => None,
            };
            assert_eq!(
                (viewport.offset, focused),
                (Some(offset), Some(self.focus.clone())),
                "{:?} at {}×{} (maximized: {})",
                app.route,
                app.layout.window_width,
                app.layout.window_height,
                app.window_maximized,
            );
        }
    }

    fn prepare_resize_search(app: &mut WalloraApp) {
        let _ = app.update(Message::WindowResized(Size::new(1280.0, 550.0)));
        let _ = app.update(Message::Navigate(Route::Search));
        let ids: Vec<_> = (0..60).map(|i| format!("w{i}")).collect();
        let refs: Vec<_> = ids.iter().map(String::as_str).collect();
        let _ = deliver_page(
            app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&refs, 1, 1, None)),
        );
    }

    #[test]
    fn renew_review_warm_refresh_clamps_virtual_rows_to_viewport() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        prepare_resize_search(&mut app);
        let kind = GalleryKind::Search;
        let size = Size::new(1280.0, 900.0);
        let _ = app.update(Message::WindowResized(size));
        let metrics = app.gallery_metrics(kind).clone();
        let offset = metrics.total_content_height(60) - metrics.viewport_height - 50.0;
        let _ = app.update(Message::GalleryScrolled {
            kind,
            offset_y: offset,
            viewport_width: metrics.avail_width,
            viewport_height: metrics.viewport_height,
            content_height: metrics.total_content_height(60),
        });
        assert!(app.gallery_metrics(kind).visible_item_range(60).start > 0);
        let mut ui = ResizeHarness::new(
            &app,
            Some(app.gallery_scrollable_id(kind).clone()),
            app.gallery_focus_id(kind).clone(),
        );
        ui.set_state(&app, offset);
        ui.assert_state(&app, offset);

        let _ = app.update(Message::GalleryRefresh(kind));
        let _ = deliver_page(
            &mut app,
            kind,
            1,
            Ok(sample_page(
                &["w0", "w1", "w2", "w3", "w4", "w5"],
                1,
                1,
                None,
            )),
        );
        ui.assert_state(&app, 0.0);
        assert_eq!(app.gallery_metrics(kind).visible_item_range(6), 0..6);
        assert_eq!(app.gallery_metrics(kind).scroll_y, 0.0);
    }

    #[test]
    fn renew_review_detail_status_transitions_keep_metadata_scroll_and_focus() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let wide = Size::new(1280.0, 500.0);
        let _ = app.update(Message::WindowResized(wide));
        let wp = sample_detail_wallpaper("dt1", Purity::Sfw);
        let _ = app.open_detail(wp.id.clone(), Some(wp.clone()), GalleryKind::Home);
        app.detail.as_mut().unwrap().metadata = DetailMetadataState::Loaded(Box::new(wp.clone()));
        let mut ui = ResizeHarness::new(
            &app,
            Some(Id::new("detail-metadata-scroll")),
            Id::new("detail-more-like-this"),
        );
        ui.set_state(&app, 100.0);
        for size in [wide, Size::new(720.0, 370.0)] {
            let _ = app.update(Message::WindowResized(size));
            for connectivity in [CacheConnectivity::Offline, CacheConnectivity::Online] {
                app.set_connectivity(connectivity);
                ui.assert_state(&app, 100.0);
            }
            for error in [
                ProviderError::Network,
                ProviderError::RateLimited { retry_after: None },
            ] {
                app.detail.as_mut().unwrap().metadata = DetailMetadataState::Failed {
                    summary: Some(wp.clone()),
                    error,
                };
                ui.assert_state(&app, 100.0);
                app.detail.as_mut().unwrap().metadata =
                    DetailMetadataState::Loaded(Box::new(wp.clone()));
                ui.assert_state(&app, 100.0);
            }
        }
    }

    #[test]
    fn renew_review_spotlight_dismissal_clears_dormant_inspector_focus() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let wide = Size::new(1440.0, 390.0);
        let _ = app.update(Message::WindowResized(wide));
        let _ = app.update(Message::Navigate(Route::Search));
        let mut page = sample_page(&["dt1"], 1, 1, None);
        page.data[0] = sample_detail_wallpaper("dt1", Purity::Sfw);
        let _ = deliver_page(&mut app, GalleryKind::Search, 1, Ok(page));
        let _ = app.update(Message::ToggleInspector);
        app.set_gallery_selected(GalleryKind::Search, Some(0));
        use iced::advanced::widget::operation::focusable;

        let trigger = app.header_ids.spotlight_button.clone();
        for width in [1080.0, 1000.0] {
            let return_focus = trigger.clone();
            let tag = Id::new("inspector-tag-42");
            let mut ui = ResizeHarness::new(&app, Some(Id::new("inspector-scroll")), tag.clone());
            ui.set_state(&app, 100.0);
            assert_eq!(ui.focused_ids(&app), [tag]);

            let _ = app.update(Message::OpenSpotlight);
            ui.operate(
                &app,
                &mut focusable::focus::<()>(app.spotlight_input_id.clone()),
            );
            assert_eq!(
                ui.focused_ids(&app),
                std::slice::from_ref(&app.spotlight_input_id)
            );
            let _ = app.update(Message::WindowResized(Size::new(width, 390.0)));
            assert!(!app.layout.inspector_docked);
            assert_eq!(
                ui.focused_ids(&app),
                std::slice::from_ref(&app.spotlight_input_id)
            );

            assert!(app.update(Message::DismissOverlay).units() > 0);
            assert_eq!(app.overlay_return_focus(trigger.clone()), return_focus);
            ui.operate(&app, &mut focusable::focus::<()>(return_focus.clone()));
            assert_eq!(ui.focused_ids(&app), std::slice::from_ref(&return_focus));
            let _ = app.update(Message::WindowResized(wide));
            assert_eq!(ui.focused_ids(&app), [return_focus]);
        }
    }

    #[test]
    fn renew_review_caption_focus_follows_all_three_placements() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let wide = Size::new(1280.0, 500.0);
        let _ = app.update(Message::WindowResized(wide));
        for control in ["window-close", "window-minimize", "window-maximize"] {
            let focus = Id::new(control);
            let mut ui = ResizeHarness::new(&app, None, focus.clone());
            ui.set_state(&app, 0.0);
            assert_eq!(ui.focused_ids(&app), std::slice::from_ref(&focus));
            for size in [Size::new(1000.0, 500.0), Size::new(720.0, 370.0), wide] {
                let _ = app.update(Message::WindowResized(size));
                assert_eq!(
                    ui.focused_ids(&app),
                    std::slice::from_ref(&focus),
                    "{control} at {size:?}"
                );
            }
        }
    }

    #[test]
    fn renew_review_filter_sheet_keeps_field_and_footer_focus_through_optional_rows() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::Navigate(Route::Search));
        let _ = app.update(Message::WindowResized(Size::new(720.0, 370.0)));
        let _ = app.update(Message::SearchToggleFiltersPanel);
        let mut ui = ResizeHarness::new(&app, None, app.search_input_ids.atleast.clone());
        ui.set_state(&app, 45.0);
        ui.assert_state(&app, 45.0);

        for sorting in [Sorting::Toplist, Sorting::DateAdded] {
            let _ = app.update(Message::SearchSelectSorting(sorting));
            ui.assert_state(&app, 45.0);
        }

        ui.focus = app.search_filters_apply_focus_id.clone();
        ui.set_state(&app, 45.0);
        for error in [Some("Enter a width and height".to_owned()), None] {
            app.search_filters_draft.as_mut().unwrap().error = error;
            ui.assert_state(&app, 45.0);
        }
    }

    #[test]
    fn renew_review_gallery_surface_transition_matrix_keeps_scroll_and_focus() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        prepare_resize_search(&mut app);
        app.window_id = Some(iced::window::Id::unique());
        let kind = GalleryKind::Search;
        let mut ui = ResizeHarness::new(
            &app,
            Some(app.gallery_scrollable_id(kind).clone()),
            app.gallery_focus_id(kind).clone(),
        );
        ui.set_state(&app, 200.0);
        type Transition = fn(&mut WalloraApp);
        let cases: &[(&str, Transition)] = &[
            ("toast shown", |app| {
                let _ = app.show_toast(HudLevel::Info, "Saved");
            }),
            ("session notice over toast", |app| {
                app.session
                    .set_notice(Some(SessionNotice::warning("Network notice")))
            }),
            ("session notice dismissed", |app| {
                let _ = app.update(Message::DismissNotice);
            }),
            ("toast dismissed", |app| {
                let _ = app.update(Message::DismissToast);
            }),
            ("offline", |app| {
                app.set_connectivity(CacheConnectivity::Offline)
            }),
            ("warm refresh loading", |app| {
                let _ = app.update(Message::GalleryRefresh(GalleryKind::Search));
            }),
            ("warm refresh rate limited", |app| {
                let _ = deliver_page(
                    app,
                    GalleryKind::Search,
                    1,
                    Err(ProviderError::RateLimited { retry_after: None }),
                );
            }),
            ("window maximized", |app| {
                let _ = app.update(Message::WindowMaximizedChanged {
                    id: app.window_id.unwrap(),
                    maximized: true,
                });
            }),
            ("window restored", |app| {
                let _ = app.update(Message::WindowMaximizedChanged {
                    id: app.window_id.unwrap(),
                    maximized: false,
                });
            }),
            ("sidebar collapsed", |app| {
                let _ = app.update(Message::ToggleSidebar);
            }),
            ("sidebar reopened", |app| {
                let _ = app.update(Message::ToggleSidebar);
            }),
            ("expanded viewport", |app| {
                let _ = app.update(Message::WindowResized(Size::new(1440.0, 500.0)));
            }),
            ("inspector docked", |app| {
                let _ = app.update(Message::ToggleInspector);
            }),
            ("scale increase undocks inspector", |app| {
                let _ = app.update(Message::SetUiScalePercent(125));
            }),
            ("scale reset redocks inspector", |app| {
                let _ = app.update(Message::SetUiScalePercent(100));
            }),
            ("compact viewport", |app| {
                let _ = app.update(Message::WindowResized(Size::new(720.0, 370.0)));
            }),
        ];
        for (label, transition) in cases {
            transition(&mut app);
            ui.assert_state(&app, 200.0);
            assert_eq!(
                ui.focused_ids(&app),
                std::slice::from_ref(&ui.focus),
                "{label}"
            );
        }
        app.set_connectivity(CacheConnectivity::Online);
        ui.assert_state(&app, 200.0);
    }

    #[test]
    fn renew_review_maximize_keeps_gallery_state_at_fixed_size() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        prepare_resize_search(&mut app);
        app.window_id = Some(iced::window::Id::unique());
        let mut ui = ResizeHarness::new(
            &app,
            Some(app.search.scrollable_id.clone()),
            app.search.focus_id.clone(),
        );
        ui.set_state(&app, 400.0);
        ui.assert_state(&app, 400.0);
        for maximized in [true, false] {
            let _ = app.update(Message::WindowMaximizedChanged {
                id: app.window_id.unwrap(),
                maximized,
            });
            ui.assert_state(&app, 400.0);
        }
    }

    #[test]
    fn renew_review_breakpoint_keeps_gallery_state() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        prepare_resize_search(&mut app);
        let mut ui = ResizeHarness::new(
            &app,
            Some(app.search.scrollable_id.clone()),
            app.search.focus_id.clone(),
        );
        ui.set_state(&app, 400.0);
        ui.assert_state(&app, 400.0);
        for size in [
            Size::new(1000.0, 550.0),
            Size::new(720.0, 370.0),
            Size::new(1280.0, 550.0),
        ] {
            let _ = app.update(Message::WindowResized(size));
            ui.assert_state(&app, 400.0);
        }
    }

    #[test]
    fn renew_review_caption_waits_for_native_maximized_state() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let id = iced::window::Id::unique();
        let _ = app.update(Message::WindowOpened(id));
        assert!(app.update(Message::WindowToggleMaximizeRequested).units() > 0);
        assert!(
            !app.window_maximized,
            "a request is not a native state change"
        );
        let size = Size::new(app.layout.window_width, app.layout.window_height);
        assert!(
            app.update(Message::WindowResized(size)).units() > 0,
            "same-size native events must still query window state"
        );
        let _ = app.update(Message::WindowMaximizedChanged {
            id,
            maximized: true,
        });
        assert!(app.window_maximized);
        assert_eq!(
            app.update(Message::WindowDragResize(iced::window::Direction::North))
                .units(),
            0
        );
        let _ = app.update(Message::WindowMaximizedChanged {
            id: iced::window::Id::unique(),
            maximized: false,
        });
        assert!(app.window_maximized);
        assert!(app.update(Message::WindowToggleMaximizeRequested).units() > 0);
        assert!(app.window_maximized);
        let _ = app.update(Message::WindowMaximizedChanged {
            id,
            maximized: false,
        });
        assert!(!app.window_maximized);
        assert!(
            app.update(Message::WindowDragResize(iced::window::Direction::North))
                .units()
                > 0
        );
    }

    #[test]
    fn renew_review_breakpoints_keep_other_route_scroll_and_focus() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let wide = Size::new(1280.0, 550.0);
        let compact = Size::new(720.0, 370.0);
        let ids: Vec<_> = (0..60).map(|i| format!("w{i}")).collect();
        let refs: Vec<_> = ids.iter().map(String::as_str).collect();
        let page = || Ok(sample_page(&refs, 1, 1, None));

        for kind in [
            GalleryKind::Home,
            GalleryKind::Collections,
            GalleryKind::Tag,
            GalleryKind::Uploader,
        ] {
            let _ = app.update(Message::WindowResized(wide));
            let _ = match kind {
                GalleryKind::Home => {
                    let _ = app.ensure_route_loaded(Route::Home);
                    deliver_page(&mut app, kind, 1, page())
                }
                GalleryKind::Collections => {
                    let _ = app.update(Message::Navigate(Route::Collections));
                    let _ = app.update(Message::CollectionsUsernameChanged("curator".into()));
                    let _ = app.update(Message::CollectionsLoadUser);
                    let _ = deliver_collection_list(
                        &mut app,
                        "curator",
                        Ok(vec![CollectionSummary {
                            id: 77,
                            label: "Nature".into(),
                            views: 5,
                            public: true,
                            count: 60,
                        }]),
                    );
                    let _ = app.update(Message::CollectionsSelectUserCollection(77));
                    deliver_collection_items(&mut app, 1, page())
                }
                GalleryKind::Tag => {
                    let _ = app.open_tag_route(42, Some("mountains".into()));
                    deliver_tag_page(&mut app, 1, page())
                }
                GalleryKind::Uploader => {
                    let _ = app.open_uploader_route("alice");
                    deliver_uploader_page(&mut app, 1, page())
                }
                GalleryKind::Search => unreachable!(),
            };
            let mut ui = ResizeHarness::new(
                &app,
                Some(app.gallery_scrollable_id(kind).clone()),
                app.gallery_focus_id(kind).clone(),
            );
            ui.set_state(&app, 200.0);
            ui.assert_state(&app, 200.0);
            for size in [compact, wide] {
                let _ = app.update(Message::WindowResized(size));
                ui.assert_state(&app, 200.0);
            }
        }

        let _ = app.update(Message::Navigate(Route::Settings));
        let mut ui = ResizeHarness::new(
            &app,
            Some(Id::new(views::settings::SCROLL_ID)),
            Id::new("settings-apply-cache-cap"),
        );
        ui.set_state(&app, 200.0);
        ui.assert_state(&app, 200.0);
        for size in [compact, wide] {
            let _ = app.update(Message::WindowResized(size));
            ui.assert_state(&app, 200.0);
        }
    }

    #[test]
    fn renew_review_detail_reflow_keeps_metadata_scroll_and_focus() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let wide = Size::new(1280.0, 500.0);
        let _ = app.update(Message::WindowResized(wide));
        let wp = sample_detail_wallpaper("dt1", Purity::Sfw);
        let _ = app.open_detail(wp.id.clone(), Some(wp.clone()), GalleryKind::Home);
        let detail = app.detail.as_mut().unwrap();
        detail.metadata = DetailMetadataState::Loaded(Box::new(wp));
        // 1:1 mode sizes the preview from decoded pixels, so it needs a real-sized image to scroll.
        detail.preview = DetailPreviewState::Loaded {
            handle: iced_image::Handle::from_rgba(1600, 1200, vec![0; 1600 * 1200 * 4]),
            stale: false,
            fallback_used: false,
        };
        let _ = app.update(Message::DetailToggleActualPixels);

        for focus in [
            Id::new("detail-more-like-this"),
            app.detail_save_focus_id.clone(),
        ] {
            let mut ui = ResizeHarness::new(&app, Some(Id::new("detail-metadata-scroll")), focus);
            ui.set_state(&app, 100.0);
            let metadata_viewport = ui.viewport.replace(Id::new("detail-preview-scroll"));
            ui.set_state(&app, 80.0);
            ui.assert_state(&app, 80.0);
            ui.viewport = metadata_viewport;
            ui.assert_state(&app, 100.0);
            for size in [Size::new(720.0, 370.0), wide] {
                let _ = app.update(Message::WindowResized(size));
                ui.assert_state(&app, 100.0);
                let metadata_viewport = ui.viewport.replace(Id::new("detail-preview-scroll"));
                ui.assert_state(&app, 80.0);
                ui.viewport = metadata_viewport;
            }
        }
    }

    #[test]
    fn renew_review_inspector_redocking_keeps_scroll_and_focus() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let wide = Size::new(1440.0, 390.0);
        let _ = app.update(Message::WindowResized(wide));
        let _ = app.update(Message::Navigate(Route::Search));
        let mut page = sample_page(&["dt1"], 1, 1, None);
        page.data[0] = sample_detail_wallpaper("dt1", Purity::Sfw);
        let _ = deliver_page(&mut app, GalleryKind::Search, 1, Ok(page));
        let _ = app.update(Message::ToggleInspector);
        app.set_gallery_selected(GalleryKind::Search, Some(0));
        let mut ui = ResizeHarness::new(
            &app,
            Some(Id::new("inspector-scroll")),
            Id::new("inspector-tag-42"),
        );
        ui.set_state(&app, 100.0);
        ui.assert_state(&app, 100.0);
        let _ = app.update(Message::WindowResized(Size::new(1000.0, 390.0)));
        assert!(!app.layout.inspector_docked);
        let mut hidden = ResizeViewport {
            id: ui.viewport.clone(),
            scroll_to: None,
            offset: None,
        };
        ui.operate(&app, &mut hidden);
        assert_eq!(hidden.offset, None);
        let _ = app.update(Message::WindowResized(wide));
        ui.assert_state(&app, 100.0);
    }

    #[test]
    fn renew_review_ctrl_wheel_zooms_before_gallery_consumes_scroll() {
        use iced::advanced::layout::{self, Layout};
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;
        use iced::{Event, Font, Pixels, Point, Rectangle};

        let renderer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let size = Size::new(1000.0, 500.0);
        let _ = app.update(Message::WindowResized(size));
        let _ = app.ensure_route_loaded(Route::Home);
        let ids: Vec<_> = (0..30).map(|i| format!("w{i}")).collect();
        let refs: Vec<_> = ids.iter().map(String::as_str).collect();
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&refs, 1, 1, None)),
        );

        let mut ui = app.view();
        let mut tree = Tree::new(&ui);
        let node =
            ui.as_widget_mut()
                .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
        let cursor = iced::mouse::Cursor::Available(Point::new(470.0, 300.0));
        let mut send = |event| {
            let mut messages = Vec::new();
            let mut shell = iced::advanced::Shell::new(&mut messages);
            ui.as_widget_mut().update(
                &mut tree,
                &event,
                Layout::new(&node),
                cursor,
                &renderer,
                &mut iced::advanced::clipboard::Null,
                &mut shell,
                &Rectangle::with_size(size),
            );
            let captured = shell.is_event_captured();
            (captured, messages)
        };
        let mods = |value| Event::Keyboard(iced::keyboard::Event::ModifiersChanged(value));
        let wheel = |delta| Event::Mouse(iced::mouse::Event::WheelScrolled { delta });
        let _ = send(mods(iced::keyboard::Modifiers::CTRL));
        let (captured, messages) = send(wheel(iced::mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 }));
        assert!(captured);
        assert!(
            matches!(messages.as_slice(), [Message::AdjustTileTargetWidth(-24)]),
            "{messages:?}"
        );
        let (_, messages) = send(wheel(iced::mouse::ScrollDelta::Pixels { x: 0.0, y: 30.0 }));
        assert!(matches!(
            messages.as_slice(),
            [Message::AdjustTileTargetWidth(24)]
        ));
        let _ = send(mods(iced::keyboard::Modifiers::empty()));
        let (captured, messages) = send(wheel(iced::mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 }));
        assert!(captured);
        assert!(
            !messages
                .iter()
                .any(|m| matches!(m, Message::GalleryScrolled { .. })),
            "the notch only starts a glide: {messages:?}"
        );
        // A frame past the glide's end lands the page on the notch's target.
        let (_, messages) = send(Event::Window(iced::window::Event::RedrawRequested(
            iced::time::Instant::now() + Duration::from_secs(1),
        )));
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, Message::GalleryScrolled { offset_y, .. } if *offset_y > 0.0)),
            "{messages:?}"
        );
    }

    /// Drives `events` through Iced's real runtime dispatch (overlays included), returning the
    /// emitted messages. Unlike calling the root widget directly, this matches what the windowed
    /// app does, so overlay-captured cursors are caught.
    /// A mouse-wheel line notch glides over a short time, so tests deliver a frame after it that
    /// is past the glide's end and the page lands where the notch aimed.
    fn glide_settle_frame(events: &[iced::Event]) -> Option<iced::Event> {
        events
            .iter()
            .any(|event| {
                matches!(
                    event,
                    iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
                        delta: iced::mouse::ScrollDelta::Lines { .. }
                    })
                )
            })
            .then(|| {
                iced::Event::Window(iced::window::Event::RedrawRequested(
                    iced::time::Instant::now() + Duration::from_secs(1),
                ))
            })
    }

    fn runtime_dispatch(
        app: &WalloraApp,
        size: Size,
        cursor: iced::Point,
        events: &[iced::Event],
    ) -> Vec<Message> {
        use iced::advanced::renderer::Headless;
        use iced::{Font, Pixels};
        use iced_runtime::user_interface::{Cache, UserInterface};

        let mut renderer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
        let mut ui = UserInterface::build(app.view(), size, Cache::default(), &mut renderer);
        let mut messages = Vec::new();
        let cursor = iced::mouse::Cursor::Available(cursor);
        // Settle hover state first, exactly like a real pointer resting on the widget.
        let moved = [iced::Event::Mouse(iced::mouse::Event::CursorMoved {
            position: cursor.position().unwrap(),
        })];
        let _ = ui.update(
            &moved,
            cursor,
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        let _ = ui.update(
            events,
            cursor,
            &mut renderer,
            &mut iced::advanced::clipboard::Null,
            &mut messages,
        );
        if let Some(frame) = glide_settle_frame(events) {
            let _ = ui.update(
                &[frame],
                cursor,
                &mut renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
        }
        messages
    }

    /// Drives one real `UserInterface` lifecycle across many events: the widget `Cache` (scroll
    /// offsets, hover and modifier state) survives between steps and every emitted message is
    /// applied to the app before the next rebuild, like the windowed runtime does.
    struct PersistentUi {
        renderer: iced::Renderer,
        cache: Option<iced_runtime::user_interface::Cache>,
        size: Size,
    }

    impl PersistentUi {
        fn new(size: Size) -> Self {
            use iced::advanced::renderer::Headless;
            use iced::{Font, Pixels};
            let renderer = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(<iced::Renderer as Headless>::new(
                    Font::default(),
                    Pixels(16.0),
                    Some("tiny-skia"),
                ))
                .unwrap();
            Self {
                renderer,
                cache: Some(iced_runtime::user_interface::Cache::default()),
                size,
            }
        }

        /// Sends `events` with the pointer at `point`, then applies every message to `app`.
        fn step(
            &mut self,
            app: &mut WalloraApp,
            point: iced::Point,
            events: &[iced::Event],
        ) -> Vec<Message> {
            let mut messages = self.step_status(app, point, events).1;
            // Line notches glide: a frame past the glide's end lands the page on its target.
            if let Some(frame) = glide_settle_frame(events) {
                messages.extend(self.step_status(app, point, &[frame]).1);
            }
            messages
        }

        /// Like [`Self::step`], also returning whether each event ended up captured.
        fn step_status(
            &mut self,
            app: &mut WalloraApp,
            point: iced::Point,
            events: &[iced::Event],
        ) -> (Vec<iced::event::Status>, Vec<Message>) {
            use iced_runtime::user_interface::UserInterface;
            let cache = self.cache.take().unwrap();
            let mut ui = UserInterface::build(app.view(), self.size, cache, &mut self.renderer);
            let mut messages = Vec::new();
            let (_, statuses) = ui.update(
                events,
                iced::mouse::Cursor::Available(point),
                &mut self.renderer,
                &mut iced::advanced::clipboard::Null,
                &mut messages,
            );
            self.cache = Some(ui.into_cache());
            for message in messages.clone() {
                let _ = app.update(message);
            }
            (statuses, messages)
        }
    }

    fn wheel_event(delta: iced::mouse::ScrollDelta) -> iced::Event {
        iced::Event::Mouse(iced::mouse::Event::WheelScrolled { delta })
    }

    /// One notch down in each unit Iced can deliver (Windows reports lines; precision devices
    /// report pixels).
    fn wheel_down_deltas() -> [iced::mouse::ScrollDelta; 2] {
        [
            iced::mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 },
            iced::mouse::ScrollDelta::Pixels { x: 0.0, y: -40.0 },
        ]
    }

    /// Points across the main page area of a 1320x840 window with the Inspector closed: the left
    /// page gutter, the page header, the grid and the area right of it. The toolbar (y < 52) and
    /// the sidebar (x < 236) are separate chrome.
    fn page_probe_points() -> Vec<iced::Point> {
        let mut points = Vec::new();
        for y in [60.0, 80.0, 100.0, 140.0, 300.0, 500.0, 800.0, 830.0] {
            for x in [240.0, 250.0, 260.0, 270.0, 300.0, 700.0, 1290.0, 1310.0] {
                points.push(iced::Point::new(x, y));
            }
        }
        points
    }

    const WHEEL_WINDOW: Size = Size::new(1320.0, 840.0);

    fn wheel_test_app(paths: &TestPaths) -> WalloraApp {
        let mut app = test_app(paths);
        app.ui_prefs.inspector_open = false;
        let _ = app.update(Message::WindowResized(WHEEL_WINDOW));
        app
    }

    fn wheel_test_page() -> Result<SearchPage, ProviderError> {
        let ids: Vec<_> = (0..120).map(|i| format!("w{i}")).collect();
        let refs: Vec<_> = ids.iter().map(String::as_str).collect();
        Ok(sample_page(&refs, 1, 1, None))
    }

    /// Loads `kind`'s gallery with 120 wallpapers (thumbnails still loading) and shows its route.
    fn show_populated_gallery(app: &mut WalloraApp, kind: GalleryKind) {
        match kind {
            GalleryKind::Home => {
                let _ = app.ensure_route_loaded(Route::Home);
                let _ = deliver_page(app, kind, 1, wheel_test_page());
            }
            GalleryKind::Search => {
                let _ = app.update(Message::Navigate(Route::Search));
                let _ = deliver_page(app, kind, 1, wheel_test_page());
            }
            GalleryKind::Collections => {
                let _ = app.update(Message::Navigate(Route::Collections));
                let _ = app.update(Message::CollectionsUsernameChanged("curator".into()));
                let _ = app.update(Message::CollectionsLoadUser);
                let _ = deliver_collection_list(
                    app,
                    "curator",
                    Ok(vec![CollectionSummary {
                        id: 77,
                        label: "Nature".into(),
                        views: 5,
                        public: true,
                        count: 120,
                    }]),
                );
                let _ = app.update(Message::CollectionsSelectUserCollection(77));
                let _ = deliver_collection_items(app, 1, wheel_test_page());
            }
            GalleryKind::Tag => {
                let _ = app.open_tag_route(42, Some("mountains".into()));
                let _ = deliver_tag_page(app, 1, wheel_test_page());
            }
            GalleryKind::Uploader => {
                let _ = app.open_uploader_route("alice");
                let _ = deliver_uploader_page(app, 1, wheel_test_page());
            }
        }
    }

    /// Asserts that every wheel notch over the page area is consumed (by a scroller or by the page
    /// wheel relay) and never silently dropped.
    fn assert_wheel_live_over_page(app: &mut WalloraApp, label: &str) {
        for delta in wheel_down_deltas() {
            for point in page_probe_points() {
                let mut ui = PersistentUi::new(WHEEL_WINDOW);
                let (statuses, messages) = ui.step_status(app, point, &[wheel_event(delta)]);
                assert_eq!(
                    statuses,
                    vec![iced::event::Status::Captured],
                    "{label}: wheel {delta:?} at {point:?} was dropped ({messages:?})"
                );
            }
        }
    }

    #[test]
    fn wheel_stays_live_across_every_gallery_page() {
        for kind in [
            GalleryKind::Home,
            GalleryKind::Search,
            GalleryKind::Collections,
            GalleryKind::Tag,
            GalleryKind::Uploader,
        ] {
            let paths = TestPaths::new();
            let mut app = wheel_test_app(&paths);
            show_populated_gallery(&mut app, kind);
            assert_wheel_live_over_page(&mut app, &format!("{kind:?}"));
        }
    }

    #[test]
    fn wheel_over_page_gutter_and_header_scrolls_the_grid() {
        for kind in [GalleryKind::Home, GalleryKind::Search] {
            let paths = TestPaths::new();
            let mut app = wheel_test_app(&paths);
            show_populated_gallery(&mut app, kind);
            // Left page gutter and page header sit outside the grid scrollable.
            for point in [
                iced::Point::new(SIDEBAR_WIDTH + app.layout.horizontal_gutter * 0.5, 400.0),
                iced::Point::new(
                    600.0,
                    app.layout.header_height + app.layout.vertical_gutter * 0.5,
                ),
            ] {
                for delta in wheel_down_deltas() {
                    let mut ui = PersistentUi::new(WHEEL_WINDOW);
                    let (_, messages) = ui.step_status(&mut app, point, &[wheel_event(delta)]);
                    let relayed = messages
                        .iter()
                        .find_map(|m| match m {
                            Message::PageWheel(forwarded) => Some(*forwarded),
                            _ => None,
                        })
                        .unwrap_or_else(|| {
                            panic!("{kind:?}: wheel at {point:?} was not relayed: {messages:?}")
                        });
                    let task = app.update(Message::PageWheel(relayed));
                    assert!(task.units() > 0, "{kind:?}: relay must scroll the grid");
                }
            }
        }
    }

    #[test]
    fn wheel_relay_targets_the_scroller_of_every_route() {
        let paths = TestPaths::new();
        let mut app = wheel_test_app(&paths);
        for (route, expected) in [
            (Route::Home, Some(app.home.scrollable_id.clone())),
            (Route::Search, Some(app.search.scrollable_id.clone())),
            (
                Route::Collections,
                Some(app.collections.scrollable_id.clone()),
            ),
            (Route::Tag(42), Some(app.tag.scrollable_id.clone())),
            (
                Route::Uploader("alice".into()),
                Some(app.uploader.scrollable_id.clone()),
            ),
            (
                Route::Detail(WallpaperId::new("d")),
                Some(Id::new(views::detail::METADATA_SCROLL_ID)),
            ),
            (Route::Settings, Some(Id::new(views::settings::SCROLL_ID))),
            (Route::Account, Some(Id::new(views::account::SCROLL_ID))),
        ] {
            app.route = route.clone();
            assert_eq!(app.page_scroll_target(), expected, "{route:?}");
            let down = app.update(Message::PageWheel(iced::mouse::ScrollDelta::Lines {
                x: 0.0,
                y: -1.0,
            }));
            assert!(down.units() > 0, "{route:?}");
        }
        // A zero-distance notch is ignored.
        let none = app.update(Message::PageWheel(iced::mouse::ScrollDelta::Lines {
            x: 0.0,
            y: 0.0,
        }));
        assert_eq!(none.units(), 0);
    }

    #[test]
    fn wheel_stays_live_on_settings_account_and_detail() {
        let paths = TestPaths::new();
        let mut app = wheel_test_app(&paths);
        let _ = app.update(Message::Navigate(Route::Settings));
        assert_wheel_live_over_page(&mut app, "Settings");
        let _ = app.update(Message::Navigate(Route::Account));
        assert_wheel_live_over_page(&mut app, "Account");

        let wp = sample_detail_wallpaper("dt1", Purity::Sfw);
        let _ = app.open_detail(wp.id.clone(), Some(wp.clone()), GalleryKind::Home);
        app.detail.as_mut().unwrap().metadata = DetailMetadataState::Loaded(Box::new(wp));
        assert_wheel_live_over_page(&mut app, "Detail (wide)");
        // The wallpaper preview is not a scroller in the wide layout: its notches reach the
        // metadata column through the relay.
        let mut ui = PersistentUi::new(WHEEL_WINDOW);
        let (_, messages) = ui.step_status(
            &mut app,
            iced::Point::new(500.0, 400.0),
            &[wheel_event(iced::mouse::ScrollDelta::Lines {
                x: 0.0,
                y: -1.0,
            })],
        );
        assert!(
            messages.iter().any(|m| matches!(m, Message::PageWheel(_))),
            "{messages:?}"
        );

        // Compact layout wraps the whole page in one scroller.
        let _ = app.update(Message::WindowResized(Size::new(720.0, 560.0)));
        let mut ui = PersistentUi::new(Size::new(720.0, 560.0));
        let (statuses, _) = ui.step_status(
            &mut app,
            iced::Point::new(300.0, 300.0),
            &[wheel_event(iced::mouse::ScrollDelta::Lines {
                x: 0.0,
                y: -1.0,
            })],
        );
        assert_eq!(statuses, vec![iced::event::Status::Captured]);
    }

    #[test]
    fn wheel_over_status_pill_scrolls_the_page_beneath() {
        let paths = TestPaths::new();
        let mut app = wheel_test_app(&paths);
        show_populated_gallery(&mut app, GalleryKind::Home);
        let _ = app.show_toast(
            HudLevel::Info,
            "Account settings and collections refreshed.",
        );
        let mut saw_relay = false;
        // The pill is centred above the bottom edge of the window.
        for y in (730..=830).step_by(5) {
            let point = iced::Point::new(WHEEL_WINDOW.width / 2.0, y as f32);
            for delta in wheel_down_deltas() {
                let mut ui = PersistentUi::new(WHEEL_WINDOW);
                let (statuses, messages) = ui.step_status(&mut app, point, &[wheel_event(delta)]);
                assert_eq!(
                    statuses,
                    vec![iced::event::Status::Captured],
                    "wheel at {point:?} under the toast was dropped ({messages:?})"
                );
                saw_relay |= messages.iter().any(|m| matches!(m, Message::PageWheel(_)));
            }
        }
        assert!(saw_relay, "the toast pill must relay wheel notches");
    }

    /// Geometry of the Home links drawer scrollable (the only id-less scroller of Home).
    fn home_drawer_bounds(ui: &mut PersistentUi, app: &WalloraApp) -> Option<iced::Rectangle> {
        use iced::advanced::widget::Operation;
        use iced::advanced::widget::operation::Scrollable;
        use iced_runtime::user_interface::UserInterface;

        struct Find(Option<iced::Rectangle>);
        impl Operation for Find {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
                visit(self);
            }
            fn scrollable(
                &mut self,
                id: Option<&Id>,
                bounds: iced::Rectangle,
                content: iced::Rectangle,
                _: iced::Vector,
                _: &mut dyn Scrollable,
            ) {
                if id.is_none() && content.height > bounds.height {
                    self.0 = Some(bounds);
                }
            }
        }
        let cache = ui.cache.take().unwrap();
        let mut built = UserInterface::build(app.view(), ui.size, cache, &mut ui.renderer);
        let mut find = Find(None);
        built.operate(&ui.renderer, &mut find);
        ui.cache = Some(built.into_cache());
        find.0
    }

    #[test]
    fn wheel_chains_from_nested_links_drawer_at_its_limit() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        // Narrow enough that the link cards wrap into more rows than the drawer shows.
        let size = Size::new(820.0, 840.0);
        let _ = app.update(Message::WindowResized(size));
        app.ui_prefs.inspector_open = false;
        show_populated_gallery(&mut app, GalleryKind::Home);
        app.home_site_gaps_expanded = true;

        let mut ui = PersistentUi::new(size);
        let drawer = home_drawer_bounds(&mut ui, &app).expect("drawer overflows its cap");
        let point = iced::Point::new(
            drawer.x + drawer.width / 2.0,
            drawer.y + drawer.height / 2.0,
        );
        let down = wheel_event(iced::mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 });
        let mut chained = None;
        for notch in 0..40 {
            let (statuses, messages) = ui.step_status(&mut app, point, std::slice::from_ref(&down));
            let relayed = messages
                .iter()
                .any(|m| matches!(m, Message::PageWheel(_) | Message::GalleryScrolled { .. }));
            if relayed {
                chained = Some(notch);
                break;
            }
            assert_eq!(
                statuses,
                vec![iced::event::Status::Captured],
                "notch {notch} neither scrolled the drawer nor reached the page"
            );
        }
        let notch = chained.expect("drawer at its limit trapped the wheel");
        // The links need a few notches first, so the drawer really scrolled before chaining.
        assert!(notch > 0, "drawer must consume notches while it can scroll");
        assert!(
            notch < 12,
            "page must receive the first notch past the limit"
        );
    }

    #[test]
    fn stuck_control_latch_does_not_turn_scrolling_into_zoom() {
        let paths = TestPaths::new();
        let mut app = wheel_test_app(&paths);
        show_populated_gallery(&mut app, GalleryKind::Home);
        let point = iced::Point::new(700.0, 300.0);
        let mut ui = PersistentUi::new(WHEEL_WINDOW);
        let _ = ui.step(
            &mut app,
            point,
            &[iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                position: point,
            })],
        );
        let mods = |m| iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(m));
        let down = wheel_event(iced::mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 });

        // Control really held: the notch zooms.
        let _ = ui.step(&mut app, point, &[mods(iced::keyboard::Modifiers::CTRL)]);
        crate::widgets::focus::TEST_CONTROL_KEY.with(|c| c.set(Some(true)));
        let messages = ui.step(&mut app, point, std::slice::from_ref(&down));
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, Message::AdjustTileTargetWidth(_))),
            "{messages:?}"
        );

        // The release was lost: the OS says Control is up, so the notch must scroll again.
        crate::widgets::focus::TEST_CONTROL_KEY.with(|c| c.set(Some(false)));
        let before = app.home.metrics.scroll_y;
        let messages = ui.step(&mut app, point, std::slice::from_ref(&down));
        crate::widgets::focus::TEST_CONTROL_KEY.with(|c| c.set(None));
        assert!(
            !messages
                .iter()
                .any(|m| matches!(m, Message::AdjustTileTargetWidth(_))),
            "{messages:?}"
        );
        assert!(app.home.metrics.scroll_y > before, "{messages:?}");
    }

    #[test]
    fn wheel_keeps_scrolling_under_a_hovered_tile_across_rebuilds() {
        let paths = TestPaths::new();
        let mut app = wheel_test_app(&paths);
        show_populated_gallery(&mut app, GalleryKind::Home);
        let ids: Vec<_> = app
            .home
            .controller
            .items()
            .iter()
            .map(|w| w.id.as_str().to_string())
            .collect();
        for id in &ids {
            let _ = deliver_thumb(
                &mut app,
                GalleryKind::Home,
                id,
                Ok(sample_loaded_thumb(false)),
            );
        }
        let point = iced::Point::new(700.0, 300.0);
        let moved = iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: point });
        let mut ui = PersistentUi::new(WHEEL_WINDOW);
        let _ = ui.step(&mut app, point, std::slice::from_ref(&moved));
        assert!(app.hovered_tile.is_some(), "pointer must rest on a tile");
        for delta in wheel_down_deltas() {
            let mut previous = app.home.metrics.scroll_y;
            for notch in 0..30 {
                let _ = ui.step(&mut app, point, &[wheel_event(delta)]);
                let now = app.home.metrics.scroll_y;
                assert!(now > previous, "notch {notch} of {delta:?} did not scroll");
                previous = now;
                if notch % 5 == 0 {
                    // Real pointers keep sending moves while the wheel spins.
                    let _ = ui.step(&mut app, point, std::slice::from_ref(&moved));
                }
            }
        }
    }

    fn hud_ticket(app: &mut WalloraApp, source: HudSource, phase: HudPhase) -> HudTicket {
        app.hud_life_mut(source)
            .expect("HUD message is showing")
            .ticket(source, phase)
    }

    #[test]
    fn route_changes_bump_the_slide_epoch_and_back_mirrors_the_direction() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let start = app.route_epoch;
        let _ = app.update(Message::Navigate(Route::Settings));
        assert_eq!(app.route_epoch, start + 1, "a new route slides in once");
        assert_eq!(app.route_dir, 1.0);
        let _ = app.update(Message::Navigate(Route::Settings));
        assert_eq!(
            app.route_epoch,
            start + 1,
            "the same route does not re-slide"
        );
        assert_eq!(route_direction(Some(&Route::Home), &Route::Home), -1.0);
        assert_eq!(route_direction(Some(&Route::Home), &Route::Search), 1.0);
        assert_eq!(route_direction(None, &Route::Home), 1.0);
    }

    #[test]
    fn bugsweep_toasts_expire_fade_and_ignore_stale_timers() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);

        // Expiry schedules a timer task and fades the matching toast out.
        let task = app.show_toast(HudLevel::Info, "Copied");
        assert!(task.units() > 0, "toast must schedule its own expiry");
        let expire = hud_ticket(&mut app, HudSource::Toast, HudPhase::Expire);
        let task = app.update(Message::HudTimer(expire));
        assert!(task.units() > 0, "the fade end is scheduled as a timer");
        assert!(app.toast.as_ref().unwrap().life.is_fading());
        // The removal timer alone ends the fade: no AnimationTick was ever delivered.
        let remove = hud_ticket(&mut app, HudSource::Toast, HudPhase::Remove);
        let _ = app.update(Message::HudTimer(remove));
        assert!(app.toast.is_none());
        assert!(
            !app.subscription_wants_frames(),
            "idle app must stop frame ticks"
        );

        // A stale timer from a replaced toast never touches the newer one.
        let _ = app.show_toast(HudLevel::Info, "One");
        let old = hud_ticket(&mut app, HudSource::Toast, HudPhase::Expire);
        let _ = app.show_toast(HudLevel::Error, "Two");
        let _ = app.update(Message::HudTimer(old));
        let current = app.toast.as_ref().unwrap();
        assert_eq!(current.message, "Two");
        assert!(!current.life.is_fading());

        // Enabling reduced motion interrupts a fade; there is no invisible frame tail.
        let expire = hud_ticket(&mut app, HudSource::Toast, HudPhase::Expire);
        let _ = app.update(Message::HudTimer(expire));
        assert!(app.toast.as_ref().unwrap().life.is_fading());
        let _ = app.update(Message::ToggleReduceMotion(true));
        assert!(app.toast.is_none());
        assert!(!app.subscription_wants_frames());

        // Reduced motion dismisses a new toast at the deadline without a fade.
        let _ = app.show_toast(HudLevel::Info, "Three");
        assert!(!app.subscription_wants_frames(), "no entrance animation");
        let expire = hud_ticket(&mut app, HudSource::Toast, HudPhase::Expire);
        let _ = app.update(Message::HudTimer(expire));
        assert!(app.toast.is_none());
    }

    #[test]
    fn session_notices_expire_like_toasts_without_animation_frames() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        app.session
            .set_notice(Some(SessionNotice::warning("Network notice")));
        // Any update adopts the notice and arms its lifetime.
        let task = app.update(Message::AnimationTick(Instant::now()));
        assert!(task.units() > 0, "a notice must schedule its expiry");
        let hud = app.notice_hud.as_ref().expect("notice tracked");
        assert_eq!(hud.life.initial_delay(), hud::ALERT_VISIBLE);

        let expire = hud_ticket(&mut app, HudSource::Notice, HudPhase::Expire);
        assert!(app.update(Message::HudTimer(expire)).units() > 0);
        assert!(app.session.notice().is_some(), "fading, not yet gone");
        // A stale copy of the expiry ticket does nothing.
        let _ = app.update(Message::HudTimer(expire));
        assert!(app.session.notice().is_some());
        let remove = hud_ticket(&mut app, HudSource::Notice, HudPhase::Remove);
        let _ = app.update(Message::HudTimer(remove));
        assert!(app.session.notice().is_none(), "removed by timer alone");
        assert!(app.notice_hud.is_none());

        // Info notices use the shorter lifetime and the same text can come back later.
        app.session.set_notice(Some(SessionNotice::info("Saved")));
        let _ = app.update(Message::AnimationTick(Instant::now()));
        assert_eq!(
            app.notice_hud.as_ref().unwrap().life.initial_delay(),
            hud::INFO_VISIBLE
        );
        // Reduce Motion: expiry removes it at once.
        let _ = app.update(Message::ToggleReduceMotion(true));
        let expire = hud_ticket(&mut app, HudSource::Notice, HudPhase::Expire);
        let _ = app.update(Message::HudTimer(expire));
        assert!(app.session.notice().is_none());
        assert!(!app.subscription_wants_frames());
    }

    #[test]
    fn hud_unmount_releases_hover_and_focus_then_rearms_on_remount() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.show_toast(HudLevel::Info, "Held toast");
        let id = app.toast.as_ref().unwrap().life.id;
        let _ = app.update(Message::HudHover(HudSource::Toast, id, true));
        let _ = app.update(Message::HudFocus(HudSource::Toast, id, true));

        app.active_overlay = Some(ActiveOverlay::CompactMenu);
        let _ = app.update(Message::AnimationTick(Instant::now()));
        assert!(!app.toast.as_ref().unwrap().life.is_held());
        let _ = app.update(Message::HudHover(HudSource::Toast, id, true));
        assert!(!app.toast.as_ref().unwrap().life.is_held());
        let hidden = hud_ticket(&mut app, HudSource::Toast, HudPhase::Expire);
        let _ = app.update(Message::HudTimer(hidden));
        assert!(!app.toast.as_ref().unwrap().life.is_fading());

        app.active_overlay = None;
        let rearmed = app.update(Message::AnimationTick(Instant::now()));
        assert!(rearmed.units() > 0);
        let expire = hud_ticket(&mut app, HudSource::Toast, HudPhase::Expire);
        let _ = app.update(Message::HudTimer(expire));
        assert!(app.toast.as_ref().unwrap().life.is_fading());
    }

    #[test]
    fn identical_session_notice_replacement_during_fade_gets_a_new_lifetime() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let notice = SessionNotice::info("Saved");
        app.session.set_notice(Some(notice.clone()));
        let _ = app.update(Message::AnimationTick(Instant::now()));
        let expire = hud_ticket(&mut app, HudSource::Notice, HudPhase::Expire);
        let _ = app.update(Message::HudTimer(expire));
        let remove = hud_ticket(&mut app, HudSource::Notice, HudPhase::Remove);

        app.session.set_notice(Some(notice));
        let _ = app.update(Message::AnimationTick(Instant::now()));
        let life = &app.notice_hud.as_ref().unwrap().life;
        assert_ne!(life.id, expire.id);
        assert!(!life.is_fading());
        assert_eq!(life.initial_delay(), hud::INFO_VISIBLE);
        let _ = app.update(Message::HudTimer(remove));
        assert!(app.session.notice().is_some());
    }

    #[test]
    fn hud_hover_and_keyboard_focus_pause_expiry_until_released() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        app.session.set_notice(Some(SessionNotice::info("Hold me")));
        let _ = app.update(Message::AnimationTick(Instant::now()));
        let _ = app.show_toast(HudLevel::Info, "Toast beside it");
        assert!(app.notice_hud.is_some() && app.toast.is_some(), "both show");

        let id = app.notice_hud.as_ref().unwrap().life.id;
        let _ = app.update(Message::HudHover(HudSource::Notice, id, true));
        let held_ticket = hud_ticket(&mut app, HudSource::Notice, HudPhase::Expire);
        let _ = app.update(Message::HudTimer(held_ticket));
        assert!(
            !app.notice_hud.as_ref().unwrap().life.is_fading(),
            "hovered notice must not fade"
        );
        // Keyboard focus keeps the hold after the pointer leaves.
        let _ = app.update(Message::HudFocus(HudSource::Notice, id, true));
        assert_eq!(
            app.update(Message::HudHover(HudSource::Notice, id, false))
                .units(),
            0
        );
        assert!(app.notice_hud.as_ref().unwrap().life.is_held());
        // Leaving re-arms a fresh expiry timer.
        let resumed = app.update(Message::HudFocus(HudSource::Notice, id, false));
        assert!(resumed.units() > 0);
        let expire = hud_ticket(&mut app, HudSource::Notice, HudPhase::Expire);
        assert_ne!(expire.epoch, held_ticket.epoch);
        let _ = app.update(Message::HudTimer(expire));
        assert!(app.notice_hud.as_ref().unwrap().life.is_fading());
        // The unrelated toast was never paused.
        assert!(!app.toast.as_ref().unwrap().life.is_held());
    }

    #[test]
    fn replacing_a_hud_pill_rechecks_the_stationary_pointer_and_ignores_old_holds() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let size = Size::new(1000.0, 720.0);
        let _ = app.update(Message::ToggleReduceMotion(true));
        let _ = app.show_toast(HudLevel::Info, "Saved");
        let old = app.toast.as_ref().unwrap().life.id;
        let point =
            scrollable_free_focusable_bounds(&app, size, &app.header_ids.toast_dismiss).center();
        let mut ui = PersistentUi::new(size);
        let moved = iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: point });
        ui.step(&mut app, point, std::slice::from_ref(&moved));
        assert!(app.toast.as_ref().unwrap().life.is_held());

        let _ = app.show_toast(HudLevel::Info, "Saved");
        let current = app.toast.as_ref().unwrap().life.id;
        let _ = app.update(Message::HudFocus(HudSource::Toast, old, true));
        assert!(!app.toast.as_ref().unwrap().life.is_held());
        let events = ui.step(&mut app, point, &[moved]);
        assert!(events.iter().any(|message| matches!(
            message,
            Message::HudHover(HudSource::Toast, id, true) if *id == current
        )));
        let _ = app.update(Message::HudHover(HudSource::Toast, old, false));
        assert!(app.toast.as_ref().unwrap().life.is_held());

        let outside = iced::Point::ORIGIN;
        ui.step(
            &mut app,
            outside,
            &[iced::Event::Mouse(iced::mouse::Event::CursorMoved {
                position: outside,
            })],
        );
        assert!(!app.toast.as_ref().unwrap().life.is_held());
    }

    #[test]
    fn settings_cards_fill_the_scroll_viewport_at_compact_and_wide_sizes() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::Navigate(Route::Settings));
        let settings_id = Id::new(views::settings::SCROLL_ID);

        for size in [Size::new(720.0, 370.0), Size::new(1320.0, 840.0)] {
            let _ = app.update(Message::WindowResized(size));
            let (_, viewport, content) = scrollable_bounds(&app, size)
                .into_iter()
                .find(|(id, _, _)| id.as_ref() == Some(&settings_id))
                .expect("Settings scrollable");
            assert!(
                (viewport.width - content.width).abs() < 0.5,
                "Settings content must fill the viewport at {size:?}: {viewport:?}, {content:?}"
            );
        }
    }

    /// Lays out `app.view()` at `size` and returns every scrollable's (id, bounds, content bounds).
    fn scrollable_bounds(
        app: &WalloraApp,
        size: Size,
    ) -> Vec<(Option<Id>, iced::Rectangle, iced::Rectangle)> {
        use iced::advanced::layout::{self, Layout};
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;
        use iced::advanced::widget::operation::{Operation, Scrollable};
        use iced::{Font, Pixels, Vector};

        #[derive(Default)]
        struct Collect(Vec<(Option<Id>, iced::Rectangle, iced::Rectangle)>);
        impl Operation for Collect {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
                visit(self);
            }
            fn scrollable(
                &mut self,
                id: Option<&Id>,
                bounds: iced::Rectangle,
                content_bounds: iced::Rectangle,
                _translation: Vector,
                _state: &mut dyn Scrollable,
            ) {
                self.0.push((id.cloned(), bounds, content_bounds));
            }
        }

        let renderer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
        let mut ui = app.view();
        let mut tree = Tree::new(&ui);
        let node =
            ui.as_widget_mut()
                .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
        let mut collect = Collect::default();
        ui.as_widget_mut()
            .operate(&mut tree, Layout::new(&node), &renderer, &mut collect);
        collect.0
    }

    /// Lays out `app.view()` at `size` and returns the ids of every keyboard-focusable widget.
    fn focusable_ids(app: &WalloraApp, size: Size) -> Vec<Id> {
        use iced::advanced::layout::{self, Layout};
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;
        use iced::advanced::widget::operation::{Focusable, Operation};
        use iced::{Font, Pixels};

        #[derive(Default)]
        struct Collect(Vec<Id>);
        impl Operation for Collect {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
                visit(self);
            }
            fn focusable(
                &mut self,
                id: Option<&Id>,
                _bounds: iced::Rectangle,
                _state: &mut dyn Focusable,
            ) {
                if let Some(id) = id {
                    self.0.push(id.clone());
                }
            }
        }

        let renderer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
        let mut ui = app.view();
        let mut tree = Tree::new(&ui);
        let node =
            ui.as_widget_mut()
                .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
        let mut collect = Collect::default();
        ui.as_widget_mut()
            .operate(&mut tree, Layout::new(&node), &renderer, &mut collect);
        collect.0
    }

    #[test]
    fn bugsweep_expanded_web_links_keep_a_usable_gallery_and_inspector_has_a_gutter() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.ensure_route_loaded(Route::Home);
        let ids: Vec<_> = (0..30).map(|i| format!("w{i}")).collect();
        let refs: Vec<_> = ids.iter().map(String::as_str).collect();
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&refs, 1, 1, None)),
        );
        let _ = app.update(Message::HomeToggleSiteGaps);
        assert!(app.home_site_gaps_expanded);

        let mut scrolled_cases = 0;
        for (size, inspector) in [
            (Size::new(720.0, 370.0), false),
            (Size::new(1100.0, 370.0), true),
            (Size::new(1306.0, 838.0), true),
        ] {
            let _ = app.update(Message::WindowResized(size));
            if app.ui_prefs.inspector_open != inspector {
                let _ = app.update(Message::ToggleInspector);
            }
            if app.layout.inspector_docked {
                let _ = app.update(Message::GallerySelectTile {
                    kind: GalleryKind::Home,
                    index: 0,
                });
            }
            assert_eq!(app.route, Route::Home);
            let scrolls = scrollable_bounds(&app, size);
            let gallery_id = app.gallery_scrollable_id(GalleryKind::Home).clone();
            let (_, gallery, _) = scrolls
                .iter()
                .find(|(id, ..)| id.as_ref() == Some(&gallery_id))
                .unwrap_or_else(|| {
                    panic!(
                        "gallery scrollable {gallery_id:?} not in {scrolls:?} route {:?}",
                        app.route
                    )
                });
            // At least one full tile row (cards are never shorter than 110 px).
            assert!(
                gallery.height >= 110.0,
                "gallery viewport too small at {size:?}: {gallery:?}"
            );
            if inspector && app.layout.inspector_docked {
                use crate::views::inspector::{
                    INSPECTOR_DOCK_MARGIN_RIGHT, INSPECTOR_SCROLLBAR_GAP, INSPECTOR_SCROLLBAR_WIDTH,
                };
                let (_, panel, content) = scrolls
                    .iter()
                    .find(|(id, ..)| id.as_ref() == Some(&Id::new("inspector-scroll")))
                    .expect("inspector scrollable");
                // Dock margin + the panel's own 14 px horizontal padding.
                assert!(
                    panel.x + panel.width
                        <= size.width - (INSPECTOR_DOCK_MARGIN_RIGHT + 14.0) + 0.5,
                    "inspector must keep a right inset at {size:?}: {panel:?}"
                );
                // When the panel scrolls, the scrollbar gets its own gutter instead of painting
                // over the content.
                if content.height > panel.height + 0.5 {
                    scrolled_cases += 1;
                    assert!(
                        content.width
                            <= panel.width - (INSPECTOR_SCROLLBAR_WIDTH + INSPECTOR_SCROLLBAR_GAP)
                                + 0.5,
                        "inspector content must leave a scrollbar gutter: {panel:?} {content:?}"
                    );
                }
            }
        }
        assert!(
            scrolled_cases > 0,
            "no case exercised a scrolling Inspector"
        );
    }

    #[test]
    fn bugsweep_short_first_page_requests_the_next_page_without_scrolling() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::WindowResized(Size::new(2560.0, 1440.0)));
        let _ = app.ensure_route_loaded(Route::Home);
        // Three items cannot overflow a 1440 px tall gallery, so no scroll event will ever fire.
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["a", "b", "c"], 1, 3, None)),
        );
        assert!(app.home.page_in_flight.is_none());
        // The footer offers "Load more" whenever more results exist, and it is focusable.
        let load_more = crate::widgets::gallery_grid::gallery_load_more_id(GalleryKind::Home);
        assert!(focusable_ids(&app, Size::new(2560.0, 1440.0)).contains(&load_more));
        let task = app.update(Message::GalleryLoadMore(GalleryKind::Home));
        assert!(task.units() > 0);
        assert!(
            app.home
                .page_in_flight
                .as_ref()
                .is_some_and(|op| op.page == 2),
            "Load more must request page 2"
        );
    }

    #[test]
    fn bugsweep_r_key_retries_the_selected_failed_thumbnail() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.ensure_route_loaded(Route::Home);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["a", "b"], 1, 1, None)),
        );
        let _ = app.view();
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Home,
            "a",
            Err(ImagePipelineError::Provider(ProviderError::Timeout)),
        );
        assert_eq!(
            GridKey::from_iced_key(&iced::keyboard::Key::Character("r".into())),
            Some(GridKey::RetryThumbnail)
        );
        let _ = app.apply_gallery_key(GalleryKind::Home, GridKey::Home);
        assert_eq!(app.home.selected, Some(0));
        let task = app.apply_gallery_key(GalleryKind::Home, GridKey::RetryThumbnail);
        assert!(task.units() > 0);
        assert!(matches!(
            app.home.thumbnails.get(&WallpaperId::new("a")),
            Some(ThumbnailEntry::InFlight { .. })
        ));
        // R on a healthy tile is a no-op and never moves selection.
        let _ = app.apply_gallery_key(GalleryKind::Home, GridKey::Right);
        let _ = app.apply_gallery_key(GalleryKind::Home, GridKey::RetryThumbnail);
        assert_eq!(app.home.selected, Some(1));
    }

    #[test]
    fn bugsweep_late_thumbnail_attempt_never_lands_on_its_replacement() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.ensure_route_loaded(Route::Home);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["a"], 1, 1, None)),
        );
        let id = WallpaperId::new("a");
        let first = in_flight_attempt(&mut app, GalleryKind::Home, &id);
        assert_ne!(first, 0);
        // The tile scrolls out (request dropped) and back in (new attempt, same generation).
        app.home.thumbnails.remove(&id);
        let _ = app.sync_gallery_thumbnails(GalleryKind::Home);
        let second = in_flight_attempt(&mut app, GalleryKind::Home, &id);
        assert!(second != 0 && second != first);

        let (generation, _) = app.gallery_generation_and_thumbnails_mut(GalleryKind::Home);
        let scope = app.session.scope();
        // A late cancellation of the first attempt must not remove the replacement slot...
        let _ = app.update(Message::ThumbnailLoaded {
            kind: GalleryKind::Home,
            attempt: first,
            generation,
            scope: scope.clone(),
            id: id.clone(),
            result: Err(ImagePipelineError::Cancelled),
        });
        // ...and a late success of the first attempt must not be applied either.
        let _ = app.update(Message::ThumbnailLoaded {
            kind: GalleryKind::Home,
            attempt: first,
            generation,
            scope,
            id: id.clone(),
            result: Ok(sample_loaded_thumb(false)),
        });
        assert_eq!(in_flight_attempt(&mut app, GalleryKind::Home, &id), second);
    }

    #[test]
    fn bugsweep_tile_zoom_skips_equal_values_and_persists_once_settled() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let start = app.ui_prefs.tile_target_width_px;
        assert_eq!(
            app.update(Message::SetTileTargetWidth(start)).units(),
            0,
            "an unchanged width must not reflow or persist"
        );
        let a = start.saturating_add(24).min(MAX_TILE_TARGET_WIDTH_PX);
        let b = a.saturating_add(24).min(MAX_TILE_TARGET_WIDTH_PX);
        let _ = app.update(Message::SetTileTargetWidth(a));
        let stale = app.tile_width_persist_gen;
        let _ = app.update(Message::SetTileTargetWidth(b));
        assert_eq!(app.ui_prefs.tile_target_width_px, b, "applies live");
        assert!(app.tile_width_unsaved);
        // A superseded timer does nothing; the latest one persists.
        let _ = app.update(Message::PersistTileTargetWidth(stale));
        assert!(app.tile_width_unsaved);
        let _ = app.update(Message::PersistTileTargetWidth(app.tile_width_persist_gen));
        assert!(!app.tile_width_unsaved);
        drop(app);
        let reloaded = test_app(&paths);
        assert_eq!(reloaded.ui_prefs.tile_target_width_px, b);
    }

    #[test]
    fn bugsweep_spotlight_refines_current_search_without_resetting_filters() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::Navigate(Route::Search));
        let mut filters = app.search.controller.filters().clone();
        filters.colors = Some("663300".into());
        let req = app.search.controller.set_filters(filters.clone()).unwrap();
        let _ = app.reload_gallery(GalleryKind::Search, req);
        app.search_colors_input = "#663300".into();

        let _ = app.update(Message::OpenSpotlight);
        app.spotlight_query = "mountains".into();
        let _ = app.update(Message::SpotlightSubmit);
        assert_eq!(app.route, Route::Search);
        assert_eq!(app.search_query_input, "mountains");
        assert_eq!(
            app.search.controller.filters().colors.as_deref(),
            Some("663300")
        );
        assert_eq!(app.search_colors_input, "#663300");
    }

    #[test]
    fn bugsweep_actual_pixels_uses_decoded_size_and_device_ratio() {
        use crate::views::detail::actual_pixel_size;
        let thumb = iced_image::Handle::from_rgba(300, 200, vec![0; 300 * 200 * 4]);
        // A thumbnail fallback is shown at its own size, never stretched to the original's.
        assert_eq!(actual_pixel_size(&thumb, 1.0), Some((300.0, 200.0)));
        // 150% Windows DPI × 100% UI: one image pixel per physical pixel.
        assert_eq!(actual_pixel_size(&thumb, 1.5), Some((200.0, 200.0 / 1.5)));
        assert_eq!(actual_pixel_size(&thumb, f32::NAN), Some((300.0, 200.0)));

        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::WindowScaleFactor(1.5));
        let _ = app.update(Message::SetUiScalePercent(125));
        assert!((app.scale_factor() * app.os_scale_factor - 1.875).abs() < 1e-6);
        let _ = app.update(Message::WindowScaleFactor(0.0));
        assert_eq!(app.os_scale_factor, 1.5, "invalid factors are ignored");
    }

    #[test]
    fn bugsweep_leaving_detail_keeps_the_save_running_and_reports_it() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.ensure_route_loaded(Route::Home);
        let wp = sample_detail_wallpaper("dl1", Purity::Sfw);
        let _ = app.open_detail(wp.id.clone(), Some(wp.clone()), GalleryKind::Home);
        let cancel = CancelToken::new();
        let (_, handle) = Task::perform(async {}, |()| Message::DetailCancelDownload).abortable();
        let scope = app.session.scope();
        app.detail.as_mut().unwrap().download = DetailDownloadState::Downloading {
            op_id: 4242,
            scope: scope.clone(),
            target: PathBuf::from("wall.png"),
            bytes_written: 10,
            total_bytes: Some(20),
            cancel: cancel.clone(),
            handle: handle.abort_on_drop(),
        };

        // Navigating away (or opening another wallpaper) must not cancel the save.
        let _ = app.update(Message::Navigate(Route::Home));
        assert!(app.detail.is_none());
        assert!(!cancel.is_cancelled());
        assert_eq!(app.background_saves.len(), 1);

        let _ = app.update(Message::DetailDownloadFinished {
            op_id: 4242,
            scope,
            id: wp.id.clone(),
            result: Ok(wallora_core::services::DownloadOutcome {
                path: PathBuf::from("C:/Pictures/wall.png"),
                bytes_written: 20,
                dimensions: (1, 1),
                collision_renamed: false,
            }),
        });
        assert!(app.background_saves.is_empty());
        let toast = app
            .toast
            .as_ref()
            .expect("finished background save is reported");
        assert!(toast.message.starts_with("Saved "), "{}", toast.message);

        // A session change still cancels background saves.
        let _ = app.open_detail(wp.id.clone(), Some(wp), GalleryKind::Home);
        let cancel = CancelToken::new();
        let (_, handle) = Task::perform(async {}, |()| Message::DetailCancelDownload).abortable();
        app.detail.as_mut().unwrap().download = DetailDownloadState::Downloading {
            op_id: 4343,
            scope: app.session.scope(),
            target: PathBuf::from("wall.png"),
            bytes_written: 0,
            total_bytes: None,
            cancel: cancel.clone(),
            handle: handle.abort_on_drop(),
        };
        app.clear_detail();
        app.cancel_background_saves();
        assert!(cancel.is_cancelled());
    }

    #[test]
    fn bugsweep_compact_menu_keeps_toolbar_actions_reachable() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let narrow = Size::new(520.0, 600.0);
        let _ = app.update(Message::WindowResized(narrow));
        assert!(app.layout.show_settings_in_menu());
        let _ = app.update(Message::ToggleCompactMenu);
        let ids = focusable_ids(&app, narrow);
        for id in [
            Id::new("gallery-zoom-slider"),
            app.header_ids.tile_fit_toggle.clone(),
            Id::new("view-option-fill"),
            app.header_ids.shortcut_help_button.clone(),
            app.header_ids.wallhaven_hub_button.clone(),
        ] {
            assert!(ids.contains(&id), "{id:?} missing from compact menu");
        }
    }

    /// On a short, narrow window the compact Menu and Keyboard Shortcuts sheets scroll inside the
    /// window, and Tab reaches their last action with that action scrolled into view.
    #[test]
    fn compact_menu_and_help_scroll_and_tab_reaches_the_last_action() {
        use iced::advanced::layout::{self, Layout};
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;
        use iced::advanced::widget::operation::{
            self, Focusable, Operation, Scrollable, focusable,
        };
        use iced::{Font, Pixels, Rectangle, Vector};

        struct FocusInfo {
            id: Option<Id>,
            /// Focused bounds mapped through every scroll ancestor, innermost first.
            visible_top: f32,
            visible_bottom: f32,
            viewport: Rectangle,
            offset: f32,
        }

        #[derive(Default)]
        struct Probe {
            pending: Option<(Rectangle, f32)>,
            ancestors: Vec<(Rectangle, f32)>,
            found: Option<FocusInfo>,
        }

        impl Operation<FocusInfo> for Probe {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation<FocusInfo>)) {
                let viewport = self.pending.take();
                self.ancestors.extend(viewport);
                visit(self);
                if viewport.is_some() {
                    self.ancestors.pop();
                }
            }
            fn scrollable(
                &mut self,
                _id: Option<&Id>,
                bounds: Rectangle,
                _content: Rectangle,
                translation: Vector,
                _state: &mut dyn Scrollable,
            ) {
                self.pending = Some((bounds, translation.y));
            }
            fn focusable(&mut self, id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
                if !state.is_focused() {
                    return;
                }
                let mut top = bounds.y;
                let mut bottom = bounds.y + bounds.height;
                let mut viewport = Rectangle::with_size(Size::new(f32::MAX, f32::MAX));
                let mut offset = 0.0;
                for (vp, off) in self.ancestors.iter().rev() {
                    top -= off;
                    bottom -= off;
                    viewport = *vp;
                    offset = *off;
                }
                self.found = Some(FocusInfo {
                    id: id.cloned(),
                    visible_top: top,
                    visible_bottom: bottom,
                    viewport,
                    offset,
                });
            }
            fn finish(&self) -> operation::Outcome<FocusInfo> {
                match &self.found {
                    Some(info) => operation::Outcome::Some(FocusInfo {
                        id: info.id.clone(),
                        visible_top: info.visible_top,
                        visible_bottom: info.visible_bottom,
                        viewport: info.viewport,
                        offset: info.offset,
                    }),
                    None => operation::Outcome::None,
                }
            }
        }

        fn run_op<T: Send + 'static>(
            app: &WalloraApp,
            tree: &mut Tree,
            renderer: &iced::Renderer,
            bounds: Size,
            op: impl Operation<T> + 'static,
        ) -> Option<T> {
            let mut ui = app.view();
            tree.diff(&ui);
            let mut current: Box<dyn Operation<T>> = Box::new(op);
            loop {
                let node = ui.as_widget_mut().layout(
                    tree,
                    renderer,
                    &layout::Limits::new(Size::ZERO, bounds),
                );
                {
                    let mut erased = operation::black_box(current.as_mut());
                    ui.as_widget_mut()
                        .operate(tree, Layout::new(&node), renderer, &mut erased);
                }
                match current.finish() {
                    operation::Outcome::None => return None,
                    operation::Outcome::Some(v) => return Some(v),
                    operation::Outcome::Chain(next) => current = next,
                }
            }
        }

        let renderer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();

        for (size, overlay) in [
            (Size::new(480.0, 247.0), ActiveOverlay::CompactMenu),
            (Size::new(520.0, 300.0), ActiveOverlay::CompactMenu),
            (Size::new(480.0, 247.0), ActiveOverlay::ShortcutHelp),
        ] {
            let paths = TestPaths::new();
            let mut app = test_app(&paths);
            let _ = app.update(Message::WindowResized(size));
            match overlay {
                ActiveOverlay::CompactMenu => {
                    assert!(app.layout.show_settings_in_menu());
                    let _ = app.update(Message::ToggleCompactMenu);
                }
                _ => {
                    let _ = app.update(Message::OpenShortcutHelp);
                }
            }
            assert_eq!(app.active_overlay, Some(overlay));

            // The sheet is a scroller that fits the window and holds more than it shows.
            let scrolls = scrollable_bounds(&app, size);
            let (_, bounds, content) = scrolls
                .iter()
                .filter(|(_, b, _)| b.y + b.height <= size.height + 0.5)
                .max_by(|a, b| a.2.height.total_cmp(&b.2.height))
                .expect("overlay scrollable");
            assert!(
                bounds.y + bounds.height <= size.height + 0.5,
                "{overlay:?} at {size:?} overflows the window: {bounds:?}"
            );
            let must_scroll = content.height > bounds.height + 0.5;
            if overlay == ActiveOverlay::ShortcutHelp && size.height < 280.0 {
                assert!(must_scroll, "long help must scroll at {size:?}");
            }

            let target = if overlay == ActiveOverlay::CompactMenu {
                app.header_ids.shortcut_help_button.clone()
            } else {
                app.shortcut_help_close_id.clone()
            };
            let last = format!("{target:?}");
            let mut tree = Tree::new(app.view());
            let mut reached = None;
            let mut scrolled = false;
            for _ in 0..40 {
                let _ = run_op(
                    &app,
                    &mut tree,
                    &renderer,
                    size,
                    focusable::focus_next::<()>(),
                );
                let _ = run_op(
                    &app,
                    &mut tree,
                    &renderer,
                    size,
                    crate::widgets::focus::reveal_focused::<()>(),
                );
                let info = run_op(&app, &mut tree, &renderer, size, Probe::default())
                    .expect("a control holds focus");
                if info.offset > 0.5 {
                    scrolled = true;
                }
                if info.id.as_ref() == Some(&target) {
                    reached = Some(info);
                    break;
                }
            }
            let info = reached.unwrap_or_else(|| panic!("Tab never reached {last} in {overlay:?}"));
            assert!(
                info.visible_top >= info.viewport.y - 0.5
                    && info.visible_bottom <= info.viewport.y + info.viewport.height + 0.5,
                "{last} not scrolled into view at {size:?}: {:?}-{:?} in {:?}",
                info.visible_top,
                info.visible_bottom,
                info.viewport
            );
            if overlay == ActiveOverlay::CompactMenu && must_scroll {
                assert!(
                    scrolled,
                    "reaching {last} at {size:?} should scroll the menu"
                );
            }
        }
    }

    /// The compact Detail toolbar keeps Back and Save visible and gives the wallpaper id its own
    /// room: no chip overlaps another, at the smallest windows too (480x247 was overlapping).
    #[test]
    fn compact_detail_toolbar_keeps_back_and_save_without_overlap() {
        for size in [
            Size::new(480.0, 247.0),
            Size::new(520.0, 300.0),
            Size::new(640.0, 360.0),
            Size::new(720.0, 370.0),
        ] {
            let paths = TestPaths::new();
            let mut app = test_app(&paths);
            let _ = app.update(Message::WindowResized(size));
            // Run both a normal Browse Save action and the longest Collections / retry case.
            for (source, origin, failed) in [
                (Route::Home, GalleryKind::Home, false),
                (Route::Collections, GalleryKind::Collections, true),
            ] {
                let _ = app.update(Message::Navigate(source.clone()));
                app.push_nav_stack(source);
                let w = sample_wallpaper("dt72", Purity::Sfw);
                let _ = app.open_detail(w.id.clone(), Some(w.clone()), origin);
                if let Some(detail) = &mut app.detail {
                    detail.metadata = DetailMetadataState::Loaded(Box::new(w));
                    if failed {
                        detail.download = DetailDownloadState::Failed {
                            message: "Test download failed".to_owned(),
                            part_path: None,
                        };
                    }
                }
                let ids = [
                    app.detail_back_focus_id.clone(),
                    app.detail_save_focus_id.clone(),
                    Id::new("detail-toggle-actual-size"),
                    Id::new("detail-refresh"),
                ];
                let rects: Vec<_> = ids
                    .iter()
                    .map(|id| scrollable_free_focusable_bounds(&app, size, id))
                    .collect();
                for (id, rect) in ids.iter().zip(&rects) {
                    assert!(
                        rect.x >= 0.0
                            && rect.x + rect.width
                                <= size.width - app.layout.horizontal_gutter + 0.5
                            && rect.y + rect.height <= 120.0,
                        "{id:?} outside the toolbar at {size:?}: {rect:?}"
                    );
                }
                for pair in rects.windows(2) {
                    assert!(
                        pair[0].x + pair[0].width <= pair[1].x + 0.5,
                        "toolbar controls overlap at {size:?}: {:?} / {:?}",
                        pair[0],
                        pair[1]
                    );
                }
                // The id text sits between Save and `1:1`; it needs room for a six-character id.
                let (save, actual) = (rects[1], rects[2]);
                let room = actual.x - (save.x + save.width);
                assert!(
                    room >= 60.0,
                    "wallpaper id has only {room}px at {size:?} (retry: {failed})"
                );
            }
        }
    }

    #[test]
    fn expanded_view_menu_keeps_gallery_controls_after_the_toolbar_redesign() {
        let size = Size::new(1280.0, 760.0);
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::WindowResized(size));
        show_populated_gallery(&mut app, GalleryKind::Home);
        assert!(app.layout.sidebar_visible);
        assert!(focusable_ids(&app, size).contains(&app.header_ids.compact_menu_button));
        assert!(!focusable_ids(&app, size).contains(&Id::new("gallery-zoom-slider")));
        let _ = app.update(Message::ToggleCompactMenu);
        assert_eq!(app.active_overlay, Some(ActiveOverlay::CompactMenu));
        let controls = focusable_ids(&app, size);
        assert!(controls.contains(&app.header_ids.compact_menu_close));
        assert!(controls.contains(&Id::new("gallery-zoom-slider")));
        assert!(controls.contains(&app.header_ids.tile_fit_toggle));
        assert!(controls.contains(&app.header_ids.inspector_toggle));
        assert!(controls.contains(&app.header_ids.shortcut_help_button));
        let _ = app.update(Message::DismissOverlay);
        assert!(app.active_overlay.is_none());
        let backdrop_target = "settings-backdrop-acrylic";
        let _ = app.update(Message::SettingsJump(backdrop_target));
        assert!(focusable_ids(&app, size).contains(&Id::new(backdrop_target)));
        assert_eq!(app.route, Route::Settings);
    }

    #[test]
    fn toolbar_always_drags_and_has_traffic_lights() {
        use iced::mouse::{Button, Event as MouseEvent};

        for width in [900.0, 1280.0] {
            let size = Size::new(width, 800.0);
            let paths = TestPaths::new();
            let mut app = test_app(&paths);
            let _ = app.update(Message::WindowResized(size));
            let mut ui = PersistentUi::new(size);
            let point = iced::Point::new(width * 0.5, 24.0);
            let messages = ui.step(
                &mut app,
                point,
                &[
                    iced::Event::Mouse(MouseEvent::CursorMoved { position: point }),
                    iced::Event::Mouse(MouseEvent::ButtonPressed(Button::Left)),
                ],
            );
            assert!(
                messages
                    .iter()
                    .any(|message| matches!(message, Message::WindowDragStart)),
                "no caption drag at {width}px"
            );
            let ids = focusable_ids(&app, size);
            assert!(ids.contains(&Id::new("window-close")));
            assert!(ids.contains(&app.header_ids.spotlight_button));
            assert!(ids.contains(&app.header_ids.compact_menu_button));
        }
    }

    #[test]
    fn view_and_settings_share_the_framing_order() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let size = Size::new(1280.0, 800.0);
        let _ = app.update(Message::WindowResized(size));
        let _ = app.update(Message::ToggleCompactMenu);
        let view = focusable_ids(&app, size);
        let order = |ids: &[Id], fill: Id, fit: Id| {
            ids.iter().position(|id| id == &fill).unwrap()
                < ids.iter().position(|id| id == &fit).unwrap()
        };
        assert!(order(
            &view,
            Id::new("view-option-fill"),
            app.header_ids.tile_fit_toggle.clone()
        ));
        let _ = app.update(Message::Navigate(Route::Settings));
        let settings = focusable_ids(&app, size);
        assert!(order(
            &settings,
            Id::new("settings-framing-cover"),
            Id::new("settings-framing-contain")
        ));
    }

    #[test]
    fn sidebar_slide_reverses_and_stops_requesting_frames() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        app.ui_prefs.reduce_motion = Some(false);
        app.apply_layout_metrics(Size::new(1280.0, 800.0));
        let start = Instant::now();
        assert_eq!(app.sidebar_progress(), 1.0);
        assert!(!app.subscription_wants_frames());

        let _ = app.toggle_sidebar_at(start);
        assert!(!app.layout.sidebar_visible);
        let halfway = start + motion::exit_of(motion::MEDIUM) / 2;
        let _ = app.update(Message::AnimationTick(halfway));
        let closing = app.sidebar_progress();
        assert!(closing > 0.0 && closing < 1.0 && app.subscription_wants_frames());

        let _ = app.toggle_sidebar_at(halfway);
        assert!(app.layout.sidebar_visible);
        assert_eq!(app.sidebar_progress(), closing);
        let next_frame = halfway + Duration::from_millis(20);
        let _ = app.update(Message::AnimationTick(next_frame));
        assert!(app.sidebar_progress() > closing);
        let _ = app.update(Message::AnimationTick(halfway + motion::MEDIUM));
        assert_eq!(app.sidebar_progress(), 1.0);
        assert!(!app.subscription_wants_frames());

        let _ = app.toggle_sidebar_at(halfway + motion::MEDIUM);
        let _ = app.update(Message::ToggleReduceMotion(true));
        assert_eq!(app.sidebar_progress(), 0.0);
        assert!(!app.subscription_wants_frames());
        let _ = app.update(Message::ToggleSidebar);
        assert_eq!(app.sidebar_progress(), 1.0);
        assert!(!app.subscription_wants_frames());
    }

    #[test]
    fn view_controls_are_available_with_or_without_sidebar() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        for (size, collapsed) in [
            (Size::new(480.0, 247.0), false),
            (Size::new(720.0, 370.0), false),
            (Size::new(1280.0, 800.0), true),
        ] {
            app.sidebar_collapsed = collapsed;
            let _ = app.update(Message::WindowResized(size));
            show_populated_gallery(&mut app, GalleryKind::Home);
            let controls = focusable_ids(&app, size);
            assert!(
                controls.contains(&app.header_ids.spotlight_button),
                "Quick search at {size:?}"
            );
            assert!(
                controls.contains(&app.header_ids.compact_menu_button),
                "View at {size:?}"
            );
            let _ = app.update(Message::ToggleCompactMenu);
            assert_eq!(app.active_overlay, Some(ActiveOverlay::CompactMenu));
            assert!(focusable_ids(&app, size).contains(&app.header_ids.shortcut_help_button));
            let _ = app.update(Message::DismissOverlay);
        }
    }

    #[test]
    fn settings_jump_keeps_target_but_normal_return_starts_at_appearance() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::SettingsJump("settings-about"));
        assert_eq!(app.settings_active_section, "settings-about");
        let _ = app.update(Message::Navigate(Route::Home));
        let _ = app.update(Message::SettingsSectionVisible("settings-about"));
        let _ = app.update(Message::Navigate(Route::Settings));
        assert_eq!(app.settings_active_section, "settings-backdrop-acrylic");
    }

    #[test]
    fn high_contrast_suspends_motion_even_with_explicit_animation_preference() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        app.ui_prefs.reduce_motion = Some(false);
        app.system_high_contrast = true;
        assert!(app.effective_reduce_motion());
        assert!(!app.subscription_wants_frames());
    }

    #[test]
    fn high_contrast_switches_the_whole_theme_not_only_the_shell() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        app.system_high_contrast = false;
        assert!(!crate::theme::is_high_contrast(&app.theme()));
        app.system_high_contrast = true;
        assert!(crate::theme::is_high_contrast(&app.theme()));
    }

    #[test]
    fn shortcut_help_lists_every_bound_key() {
        use crate::widgets::spotlight::SHORTCUT_HELP_ENTRIES;
        let keys: Vec<&str> = SHORTCUT_HELP_ENTRIES.iter().map(|(k, _)| *k).collect();
        for needed in [
            "?",
            "Tab / Shift Tab",
            "↑ / ↓",
            "PgUp / PgDn",
            "Home / End",
            "Enter",
            "R",
            "[ / ]",
        ] {
            assert!(keys.contains(&needed), "help is missing {needed:?}");
        }
        // Each listed bare key really is bound.
        use iced::keyboard::{Key, key::Named};
        for (key, expected) in [
            (Key::Named(Named::ArrowDown), GridKey::Down),
            (Key::Named(Named::PageDown), GridKey::PageDown),
            (Key::Named(Named::Home), GridKey::Home),
            (Key::Named(Named::Enter), GridKey::Activate),
            (Key::Character("r".into()), GridKey::RetryThumbnail),
        ] {
            assert_eq!(GridKey::from_iced_key(&key), Some(expected));
        }
    }

    #[test]
    fn bugsweep_resident_thumbnails_are_bounded_by_bytes_not_only_count() {
        let ids: Vec<String> = (0..20).map(|i| format!("m{i}")).collect();
        let items: Vec<Wallpaper> = ids
            .iter()
            .map(|id| sample_wallpaper(id, Purity::Sfw))
            .collect();
        // 20 × 4 MiB = 80 MiB: far under the count cap, over the byte cap.
        let big = 4 * 1024 * 1024;
        let mut thumbnails: HashMap<WallpaperId, ThumbnailEntry> = items
            .iter()
            .map(|w| {
                (
                    w.id.clone(),
                    ThumbnailEntry::Loaded {
                        handle: iced_image::Handle::from_rgba(1024, 1024, vec![0u8; big]),
                        stale: false,
                    },
                )
            })
            .collect();
        evict_excess_loaded_thumbnails(&mut thumbnails, &items, &(0..2));
        let resident: usize = thumbnails
            .values()
            .map(|e| match e {
                ThumbnailEntry::Loaded { handle, .. } => thumbnail_resident_bytes(handle),
                _ => 0,
            })
            .sum();
        assert!(resident <= MAX_RESIDENT_THUMBNAIL_BYTES, "{resident}");
        // Visible tiles are never evicted; the farthest ones go first.
        assert!(thumbnails.contains_key(&items[0].id) && thumbnails.contains_key(&items[1].id));
        assert!(!thumbnails.contains_key(&items[19].id));
    }

    #[test]
    fn review2_unsaved_tile_width_survives_native_close_paths() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let width = app
            .ui_prefs
            .tile_target_width_px
            .saturating_add(48)
            .min(MAX_TILE_TARGET_WIDTH_PX);
        let _ = app.update(Message::SetTileTargetWidth(width));
        assert!(app.tile_width_unsaved);
        // Native close (Alt+F4, taskbar, OS X button) never sends WindowCloseRequested and the
        // debounce timer never fires: the close event and Drop must both flush.
        let _ = app.update(Message::WindowClosed);
        assert!(!app.tile_width_unsaved);
        let _ = app.update(Message::SetTileTargetWidth(width - 24));
        drop(app); // Drop alone also flushes.
        assert_eq!(test_app(&paths).ui_prefs.tile_target_width_px, width - 24);
    }

    #[test]
    fn review2_thumbnail_budget_is_enforced_when_a_thumbnail_lands() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.ensure_route_loaded(Route::Home);
        let ids: Vec<String> = (0..40).map(|i| format!("b{i}")).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&refs, 1, 1, None)),
        );
        let _ = app.view();
        let big = 4 * 1024 * 1024;
        // Off-screen tiles already hold 72 MiB (over the 64 MiB budget) without any scroll.
        for id in &ids[22..40] {
            app.home.thumbnails.insert(
                WallpaperId::new(id.as_str()),
                ThumbnailEntry::Loaded {
                    handle: iced_image::Handle::from_rgba(1024, 1024, vec![0u8; big]),
                    stale: false,
                },
            );
        }
        let visible_id = app.home.controller.items()[0].id.clone();
        assert_ne!(
            in_flight_attempt(&mut app, GalleryKind::Home, &visible_id),
            0
        );
        let _ = deliver_thumb(
            &mut app,
            GalleryKind::Home,
            visible_id.as_str(),
            Ok(LoadedThumbnail {
                handle: iced_image::Handle::from_rgba(1024, 1024, vec![0u8; big]),
                stale: false,
                source: ImageSource::Network,
            }),
        );
        let (_, bytes) = loaded_thumbnail_totals(&app.home.thumbnails);
        assert!(bytes <= MAX_RESIDENT_THUMBNAIL_BYTES, "{bytes}");
        assert!(matches!(
            app.home.thumbnails.get(&visible_id),
            Some(ThumbnailEntry::Loaded { .. })
        ));
    }

    #[test]
    fn review2_background_save_blocks_duplicates_and_detail_stepping_continues() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.ensure_route_loaded(Route::Home);
        let mut page = sample_page(&["s1", "s2"], 1, 1, None);
        page.data[0] = sample_detail_wallpaper("s1", Purity::Sfw);
        page.data[1] = sample_detail_wallpaper("s2", Purity::Sfw);
        let _ = deliver_page(&mut app, GalleryKind::Home, 1, Ok(page));
        let first = app.home.controller.items()[0].clone();
        let _ = app.open_detail(first.id.clone(), Some(first.clone()), GalleryKind::Home);
        let cancel = CancelToken::new();
        let (_, handle) = Task::perform(async {}, |()| Message::DetailCancelDownload).abortable();
        let detail = app.detail.as_mut().unwrap();
        detail.metadata = DetailMetadataState::Loaded(Box::new(first.clone()));
        detail.download = DetailDownloadState::Downloading {
            op_id: 77,
            scope: app.session.scope(),
            target: PathBuf::from("s1.jpg"),
            bytes_written: 0,
            total_bytes: None,
            cancel: cancel.clone(),
            handle: handle.abort_on_drop(),
        };

        // Stepping to the next wallpaper is allowed and moves the save to the background.
        let _ = app.update(Message::DetailStepNext);
        assert_eq!(app.route, Route::Detail(WallpaperId::new("s2")));
        assert!(app.is_saving_in_background(&first.id));
        assert!(!cancel.is_cancelled());

        // Back in the gallery, the Inspector cannot start a second save of the same wallpaper.
        let _ = app.update(Message::Navigate(Route::Home));
        app.set_gallery_selected(GalleryKind::Home, Some(0));
        let _ = app.start_detail_or_inspector_save_dialog();
        assert!(app.detail.is_none(), "no duplicate save may start");
    }

    #[test]
    fn review2_inspector_error_clears_when_full_metadata_arrives_and_retry_recovers() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::WindowResized(Size::new(1400.0, 800.0)));
        let _ = app.ensure_route_loaded(Route::Home);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["e1"], 1, 1, None)),
        );
        let _ = app.update(Message::ToggleInspector);
        let _ = app.update(Message::GallerySelectTile {
            kind: GalleryKind::Home,
            index: 0,
        });
        let (id, op_id, scope) = match &app.inspector_in_flight {
            Some((id, op)) => (id.clone(), op.id, op.scope.clone()),
            None => panic!("inspector fetch expected"),
        };
        let _ = app.update(Message::InspectorMetadataLoaded {
            op_id,
            scope,
            id: id.clone(),
            result: Box::new(Err(ProviderError::Timeout)),
        });
        assert!(app.inspector_error.is_some());
        // Reselecting does not loop the failed fetch...
        let _ = app.update(Message::GallerySelectTile {
            kind: GalleryKind::Home,
            index: 0,
        });
        assert!(app.inspector_in_flight.is_none());
        // ...Retry issues a new one.
        assert!(app.update(Message::InspectorRetryMetadata).units() > 0);
        assert!(app.inspector_in_flight.is_some() && app.inspector_error.is_none());

        // Full metadata from any source (e.g. Detail) clears a stale failure.
        app.inspector_error = Some((id.clone(), "Timed out".into()));
        let mut untagged = sample_detail_wallpaper("e1", Purity::Sfw);
        untagged.tags.clear();
        app.cache_inspector_wallpaper(untagged);
        assert!(app.inspector_error.is_none());
    }

    #[test]
    fn review2_spotlight_refine_drops_similarity_and_inspector_key_ignored_off_gallery() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::Navigate(Route::Search));
        app.similarity_context = Some(SimilarityContext {
            wallpaper_id: WallpaperId::new("like"),
            scope: app.session.scope(),
            generation: 1,
            denied: true,
        });
        let _ = app.update(Message::OpenSpotlight);
        app.spotlight_query = "rain".into();
        let _ = app.update(Message::SpotlightSubmit);
        assert!(app.similarity_context.is_none());

        // `I` on a route without an Inspector does nothing, even when narrow.
        let _ = app.update(Message::WindowResized(Size::new(900.0, 600.0)));
        let _ = app.update(Message::Navigate(Route::Settings));
        let before = app.ui_prefs.inspector_open;
        let _ = app.update(Message::ToggleInspector);
        assert_eq!(app.ui_prefs.inspector_open, before);
        assert!(app.toast.is_none());

        // Window activation drives the traffic-light inactive state.
        let _ = app.update(Message::WindowActivated(false));
        assert!(!app.window_active);
        let _ = app.update(Message::WindowActivated(true));
        assert!(app.window_active);
    }

    #[test]
    fn review3_spotlight_toggle_inspector_works_while_bare_key_is_blocked() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::WindowResized(Size::new(1400.0, 800.0)));
        let _ = app.ensure_route_loaded(Route::Home);
        let _ = app.update(Message::OpenSpotlight);
        assert_eq!(app.active_overlay, Some(ActiveOverlay::Spotlight));
        let before = app.ui_prefs.inspector_open;
        // The bare `I` key does nothing while Spotlight owns the keyboard...
        let _ = app.update(Message::InspectorShortcut);
        assert_eq!(app.ui_prefs.inspector_open, before);
        // ...but Spotlight's "Toggle Inspector" quick action still toggles it.
        assert!(
            focusable_ids(&app, Size::new(1400.0, 800.0))
                .contains(&Id::new("spotlight-toggle-inspector"))
        );
        let _ = app.update(Message::ToggleInspector);
        assert_eq!(app.ui_prefs.inspector_open, !before);
        // Without an overlay the bare key toggles as before.
        let _ = app.update(Message::DismissOverlay);
        let _ = app.update(Message::InspectorShortcut);
        assert_eq!(app.ui_prefs.inspector_open, before);
    }

    #[test]
    fn bugsweep_wheel_scrolls_gallery_while_hovering_a_tile() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let size = Size::new(1000.0, 500.0);
        let _ = app.update(Message::WindowResized(size));
        let _ = app.ensure_route_loaded(Route::Home);
        let ids: Vec<_> = (0..30).map(|i| format!("w{i}")).collect();
        let refs: Vec<_> = ids.iter().map(String::as_str).collect();
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&refs, 1, 1, None)),
        );
        let point = iced::Point::new(470.0, 300.0);

        // Pointer enters a tile: the app must receive the hover and finish the hover animation.
        let hover = runtime_dispatch(&app, size, point, &[]);
        let enter = hover
            .into_iter()
            .find(|m| matches!(m, Message::GalleryHoverEnter { .. }))
            .expect("cursor must rest on a tile");
        let _ = app.update(enter);
        let _ = app.update(Message::AnimationTick(
            app.hover_anim_now + Duration::from_millis(500),
        ));
        assert!(app.hovered_tile.is_some());

        let wheel = |delta| iced::Event::Mouse(iced::mouse::Event::WheelScrolled { delta });
        for delta in [
            iced::mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 },
            iced::mouse::ScrollDelta::Pixels { x: 0.0, y: -40.0 },
        ] {
            let messages = runtime_dispatch(&app, size, point, &[wheel(delta)]);
            assert!(
                messages.iter().any(
                    |m| matches!(m, Message::GalleryScrolled { offset_y, .. } if *offset_y > 0.0)
                ),
                "wheel over hovered tile must scroll the gallery: {messages:?}"
            );
        }

        // Ctrl+wheel over the hovered tile still zooms instead of scrolling.
        let messages = runtime_dispatch(
            &app,
            size,
            point,
            &[
                iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(
                    iced::keyboard::Modifiers::CTRL,
                )),
                wheel(iced::mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 }),
            ],
        );
        assert!(
            messages
                .iter()
                .any(|m| matches!(m, Message::AdjustTileTargetWidth(-24))),
            "{messages:?}"
        );
    }

    #[test]
    fn renew_review_live_scale_reflows_shell_and_keyboard_grid() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.ensure_route_loaded(Route::Home);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(
                &["a", "b", "c", "d", "e", "f", "g"],
                1,
                1,
                None,
            )),
        );
        let _ = app.update(Message::WindowResized(Size::new(1700.0, 720.0)));
        let _ = app.update(Message::ToggleInspector);
        assert!(app.layout.sidebar_visible && app.layout.inspector_docked);
        let original_columns = app.home.metrics.columns();

        let _ = app.update(Message::SetUiScalePercent(150));
        assert!((app.layout.window_width - 1700.0 / 1.5).abs() < 0.01);
        assert!(app.home.metrics.columns() < original_columns);
        app.home.selected = Some(0);
        let _ = app.apply_gallery_key(GalleryKind::Home, GridKey::Down);
        assert_eq!(app.home.selected, Some(app.home.metrics.columns()));

        let _ = app.update(Message::WindowResized(Size::new(1000.0, 460.0)));
        assert!(!app.layout.sidebar_visible && !app.layout.inspector_docked);
        let _ = app.update(Message::AdjustUiScalePercent(-10));
        assert!(app.layout.sidebar_visible && !app.layout.inspector_docked);
        let _ = app.update(Message::ResetUiScale);
        assert!(app.layout.sidebar_visible && app.layout.inspector_docked);
        assert!((app.layout.window_height - 690.0).abs() < 0.01);
    }

    #[test]
    fn renew_review_hidden_inspector_single_click_opens_detail() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.ensure_route_loaded(Route::Home);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["a", "b"], 1, 1, None)),
        );
        // Open the Inspector while wide, then narrow below the docking width.
        let _ = app.update(Message::WindowResized(Size::new(1400.0, 600.0)));
        let _ = app.update(Message::ToggleInspector);
        let _ = app.update(Message::WindowResized(Size::new(1000.0, 600.0)));
        assert!(app.ui_prefs.inspector_open && !app.layout.inspector_docked);
        // Pressing I while too narrow explains instead of flipping the hidden preference.
        let _ = app.update(Message::ToggleInspector);
        assert!(app.ui_prefs.inspector_open);
        assert!(app.toast.is_some());
        let _ = app.update(Message::GallerySelectTile {
            kind: GalleryKind::Home,
            index: 1,
        });
        assert_eq!(app.route, Route::Detail(WallpaperId::new("b")));
        assert!(app.inspector_in_flight.is_none());
    }

    #[test]
    fn renew_review_failed_warm_refresh_keeps_thumbnail_error_and_restarts_pending_load() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let kind = GalleryKind::Home;
        let _ = app.ensure_route_loaded(Route::Home);
        let _ = deliver_page(
            &mut app,
            kind,
            1,
            Ok(sample_page(&["failed", "pending", "loaded"], 1, 2, None)),
        );
        let _ = deliver_thumb(
            &mut app,
            kind,
            "failed",
            Err(ImagePipelineError::Provider(ProviderError::Timeout)),
        );
        let _ = deliver_thumb(&mut app, kind, "loaded", Ok(sample_loaded_thumb(false)));
        let pending = WallpaperId::new("pending");
        let old_generation = app.home.controller.generation();
        assert!(matches!(
            app.home.thumbnails.get(&pending),
            Some(ThumbnailEntry::InFlight { .. })
        ));

        let _ = app.update(Message::GalleryRefresh(kind));
        let _ = deliver_page(&mut app, kind, 1, Err(ProviderError::Timeout));

        assert_eq!(app.home.controller.items().len(), 3);
        assert!(matches!(
            app.home.thumbnail_state(&WallpaperId::new("failed")),
            ThumbnailViewState::Failed { .. }
        ));
        assert!(matches!(
            app.home.thumbnail_state(&WallpaperId::new("loaded")),
            ThumbnailViewState::Loaded { .. }
        ));
        assert!(matches!(
            app.home.thumbnails.get(&pending),
            Some(ThumbnailEntry::InFlight { generation, .. })
                if *generation == app.home.controller.generation() && *generation != old_generation
        ));
    }

    #[test]
    fn live_inspector_select_vs_double_click_quick_look_and_idle_animation_budget() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        assert!(app.ensure_route_loaded(Route::Home).units() > 0);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["a1", "a2", "a3"], 1, 1, None)),
        );

        // Idle state must not drive window::frames animations.
        assert!(!app.hover_anim.is_animating(app.hover_anim_now));
        let start = app.hover_anim_now;
        let _ = app.update(Message::GalleryHoverEnter {
            kind: GalleryKind::Home,
            index: 1,
        });
        assert!(app.hover_anim.is_animating(app.hover_anim_now));
        let _ = app.update(Message::AnimationTick(start + Duration::from_millis(500)));
        assert!(!app.hover_anim.is_animating(app.hover_anim_now));
        let _ = app.update(Message::GalleryHoverExit {
            kind: GalleryKind::Home,
            index: 1,
        });

        // Turning on Inspector keeps single-click inside gallery and fetches full metadata for Inspector.
        let _ = app.update(Message::ToggleInspector);
        assert!(app.ui_prefs.inspector_open);

        let select_task = app.update(Message::GallerySelectTile {
            kind: GalleryKind::Home,
            index: 1,
        });
        assert!(select_task.units() > 0);
        assert_eq!(app.route, Route::Home);
        assert_eq!(app.home.selected, Some(1));
        let (insp_id, op_id, scope) = match &app.inspector_in_flight {
            Some((id, op)) => (id.clone(), op.id, op.scope.clone()),
            None => panic!("expected inspector metadata fetch in flight"),
        };
        assert_eq!(insp_id, WallpaperId::new("a2"));
        let full_a2 = sample_detail_wallpaper("a2", Purity::Sfw);
        let _ = app.update(Message::InspectorMetadataLoaded {
            op_id,
            scope,
            id: insp_id,
            result: Box::new(Ok(full_a2)),
        });
        assert!(app.inspector_cache.contains_key(&WallpaperId::new("a2")));

        // Double-click (GalleryOpenTile) enters Quick Look / Detail theater.
        let _ = app.update(Message::GalleryOpenTile {
            kind: GalleryKind::Home,
            index: 2,
        });
        assert_eq!(app.route, Route::Detail(WallpaperId::new("a3")));

        // Prev / Next step cleanly across gallery neighbors & toggle 1:1 actual pixels.
        let _ = app.update(Message::DetailStepPrev);
        assert_eq!(app.route, Route::Detail(WallpaperId::new("a2")));
        assert_eq!(app.home.selected, Some(1));
        let _ = app.update(Message::DetailStepNext);
        assert_eq!(app.route, Route::Detail(WallpaperId::new("a3")));
        let _ = app.update(Message::DetailToggleActualPixels);
        assert!(app.detail_actual_pixels);

        // Space (Quick Look) toggles back out to Home, then back into Detail for selected tile.
        let _ = app.update(Message::GalleryOpenQuickLook);
        assert_eq!(app.route, Route::Home);
        let _ = app.update(Message::GalleryOpenQuickLook);
        assert_eq!(app.route, Route::Detail(WallpaperId::new("a3")));
    }

    #[test]
    fn detail_color_search_spotlight_shortcuts_and_ui_preferences_persist() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);

        // Color Studio click routes directly to Search filtered by normalized hex color.
        assert!(
            app.update(Message::DetailSearchColor("#FF7A1A".into()))
                .units()
                > 0
        );
        assert_eq!(app.route, Route::Search);
        assert_eq!(app.search_colors_input, "#ff7a1a");
        assert_eq!(
            app.search.controller.filters().colors.as_deref(),
            Some("ff7a1a")
        );

        // Filter modal presets & active filter chip removal.
        let _ = app.update(Message::SearchToggleFiltersPanel);
        let _ = app.update(Message::SearchPresetResolution("3840x2160".into()));
        let _ = app.update(Message::SearchPresetRatio("21x9".into()));
        let _ = app.update(Message::SearchPresetColor("cc3333".into()));
        assert!(app.update(Message::SearchSubmit).units() > 0);
        assert_eq!(app.search_colors_input, "#cc3333");
        assert_eq!(app.search.controller.filters().resolutions.len(), 1);
        assert_eq!(app.search.controller.filters().ratios.len(), 1);
        let _ = app.update(Message::SearchRemoveResolution("3840x2160".into()));
        let _ = app.update(Message::SearchRemoveRatio("21x9".into()));
        let _ = app.update(Message::SearchRemoveColor);
        assert!(app.search_colors_input.is_empty());
        assert!(app.search.controller.filters().colors.is_none());

        // Spotlight Ctrl+K & Shortcut Help ? overlays + query handoff.
        let _ = app.update(Message::OpenShortcutHelp);
        assert_eq!(app.active_overlay, Some(ActiveOverlay::ShortcutHelp));
        let _ = app.update(Message::EscapePressed { captured: false });
        assert_eq!(app.active_overlay, None);

        let _ = app.update(Message::OpenSpotlight);
        assert_eq!(app.active_overlay, Some(ActiveOverlay::Spotlight));
        let _ = app.update(Message::SpotlightQueryChanged("cyberpunk".into()));
        let _ = app.update(Message::SpotlightInsertToken("type:png"));
        assert_eq!(app.spotlight_query, "cyberpunk type:png");
        let _ = app.update(Message::SpotlightSubmit);
        assert_eq!(app.active_overlay, None);
        assert_eq!(app.route, Route::Search);
        assert_eq!(app.search_query_input, "cyberpunk type:png");

        // UI preferences persist cleanly across restart.
        let _ = app.update(Message::SetUiScalePercent(125));
        let _ = app.update(Message::SetTileTargetWidth(420));
        let _ = app.update(Message::SetBackdropMode(BackdropMode::Mica));
        let _ = app.update(Message::ToggleReduceMotion(true));
        let _ = app.update(Message::ToggleAlwaysShowMeta(true));
        let _ = app.update(Message::SetTileFitMode(false));
        assert_eq!(app.scale_factor(), 1.25);
        assert_eq!(app.home.metrics.tile_target_width, 420.0);

        drop(app);
        let reloaded = test_app(&paths);
        assert_eq!(reloaded.ui_prefs.ui_scale_percent, 125);
        assert_eq!(reloaded.ui_prefs.tile_target_width_px, 420);
        assert_eq!(reloaded.ui_prefs.backdrop_mode, BackdropMode::Mica);
        assert_eq!(reloaded.ui_prefs.reduce_motion, Some(true));
        assert!(reloaded.ui_prefs.always_show_tile_meta);
        assert!(!reloaded.ui_prefs.tile_fit_cover);
    }

    #[test]
    fn glass_appearance_follows_preferences_and_os_switches() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        app.vibrancy_active = true;
        assert!(!app.glass_appearance_for_surface(true).dwm_active);
        assert_eq!(
            app.glass_appearance_for_surface(false).mode,
            crate::theme::GlassMode::Glass
        );

        app.system_transparency = false;
        assert_eq!(
            app.glass_appearance_for_surface(false).mode,
            crate::theme::GlassMode::Frosted
        );
        assert_eq!(
            app.dwm_backdrop_mode(),
            BackdropMode::Solid,
            "DWM backdrop is cleared too"
        );
        app.system_transparency = true;
        assert_eq!(app.dwm_backdrop_mode(), BackdropMode::Acrylic);

        app.ui_prefs.backdrop_mode = BackdropMode::Solid;
        assert_eq!(
            app.glass_appearance_for_surface(false).mode,
            crate::theme::GlassMode::Frosted
        );
        assert!(!app.glass_appearance_for_surface(false).dwm_active);
        app.ui_prefs.backdrop_mode = BackdropMode::Acrylic;

        app.system_high_contrast = true;
        assert_eq!(
            app.glass_appearance_for_surface(false).mode,
            crate::theme::GlassMode::Solid
        );
        assert!(
            app.effective_reduce_motion(),
            "high contrast never animates"
        );
        assert_eq!(app.dwm_backdrop_mode(), BackdropMode::Solid);
        app.system_high_contrast = false;

        app.ui_prefs.reduce_motion = Some(true);
        assert!(app.glass_appearance_for_surface(false).reduce_motion);
    }

    #[test]
    fn the_shell_stacks_the_backdrop_below_the_chrome_without_taking_input() {
        use iced::Rectangle;
        use iced::advanced::layout::{self, Layout};
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;
        use iced::mouse;
        let paths = TestPaths::new();
        let app = test_app(&paths);
        let renderer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime")
            .block_on(<iced::Renderer as Headless>::new(
                iced::Font::default(),
                iced::Pixels(16.0),
                Some("tiny-skia"),
            ))
            .expect("tiny-skia");
        let size = Size::new(1400.0, 900.0);
        let mut view = app.view();
        let mut tree = Tree::new(&view);
        let node = view.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, size),
        );
        // Root stack: the backdrop covers the window and sits first (bottom).
        let layers: Vec<_> = Layout::new(&node).children().collect();
        assert!(layers.len() >= 2, "ambient backdrop plus the shell");
        assert_eq!(layers[0].bounds(), Rectangle::with_size(size));
        // Over empty window chrome the cursor still falls through to the pointer-less backdrop.
        assert_eq!(
            view.as_widget().mouse_interaction(
                &tree,
                Layout::new(&node),
                mouse::Cursor::Available(iced::Point::new(700.0, 25.0)),
                &Rectangle::with_size(size),
                &renderer,
            ),
            mouse::Interaction::None
        );
    }

    /// Every gallery page keeps one full, real tile row (the grid's own padding plus the tile
    /// height the grid will draw at that size) at the smallest shell sizes, with the route's
    /// optional chrome (folded options drawer, expanded Home links) both closed and open.
    #[test]
    fn compact_gallery_routes_keep_a_full_tile_row() {
        use crate::widgets::gallery_grid::{GRID_PADDING, MIN_TILE_HEIGHT};
        /// Floor for an open folded drawer on windows shorter than 360 px (480x247 is the extreme).
        const MIN_OPEN_GALLERY_VIEWPORT: f32 = 64.0;
        let mut measured = Vec::new();
        let mut failures = Vec::new();
        for size in [
            Size::new(480.0, 247.0),
            Size::new(480.0, 300.0),
            Size::new(640.0, 360.0),
            Size::new(720.0, 370.0),
            Size::new(1100.0, 370.0),
            Size::new(1280.0, 800.0),
        ] {
            for kind in [
                GalleryKind::Home,
                GalleryKind::Search,
                GalleryKind::Collections,
                GalleryKind::Tag,
                GalleryKind::Uploader,
            ] {
                for chrome_open in [false, true] {
                    let paths = TestPaths::new();
                    let mut app = test_app(&paths);
                    app.ui_prefs.inspector_open = false;
                    let _ = app.update(Message::WindowResized(size));
                    show_populated_gallery(&mut app, kind);
                    if chrome_open {
                        match kind {
                            GalleryKind::Home => {
                                let _ = app.update(Message::HomeToggleSiteGaps);
                            }
                            GalleryKind::Search => continue,
                            _ if app.layout.compact_height => {
                                let _ = app.update(Message::ToggleCompactOptions);
                                assert!(app.compact_options_open(), "{kind:?} options drawer");
                            }
                            _ => continue,
                        }
                    }
                    let id = app.gallery_scrollable_id(kind).clone();
                    let scrolls = scrollable_bounds(&app, size);
                    let (_, bounds, content) = scrolls
                        .iter()
                        .find(|(sid, ..)| sid.as_ref() == Some(&id))
                        .cloned()
                        .unwrap_or_else(|| panic!("{kind:?} gallery scrollable missing"));
                    // The runtime reports the real viewport back, and the grid sizes its tiles
                    // from it: measure the row the grid will actually draw.
                    let _ = app.update(Message::GalleryScrolled {
                        kind,
                        offset_y: 0.0,
                        viewport_width: bounds.width,
                        viewport_height: bounds.height,
                        content_height: content.height,
                    });
                    let height = bounds.height;
                    let tile = app.gallery_metrics(kind).tile_height();
                    let row = GRID_PADDING + tile;
                    measured.push(format!(
                        "{kind:?} {size:?} chrome_open={chrome_open}: viewport {height} / row {row}"
                    ));
                    // A folded drawer is the user's own choice and cannot always leave a whole
                    // row on very short windows; there it must still leave a scrollable sliver.
                    let required = if chrome_open && size.height < 360.0 {
                        MIN_OPEN_GALLERY_VIEWPORT
                    } else {
                        row
                    };
                    if height < required || (tile > MIN_TILE_HEIGHT && height < row) {
                        failures.push(format!(
                            "{kind:?} at {size:?} (chrome open: {chrome_open}): gallery viewport \
                             {height}px, tile row {row}px, required {required}px"
                        ));
                    }
                }
            }
        }
        eprintln!("{}", measured.join("\n"));
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    /// `WALLORA_GLASS_OFF`, `BackdropMode::Solid`, a disabled Windows transparency setting and high
    /// contrast all share one CPU fallback: no glass or aurora WGSL runs, in the same state.
    #[test]
    fn every_fallback_condition_bypasses_both_shaders_consistently() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        app.system_transparency = true;
        app.system_high_contrast = false;
        app.glass_off = false;
        app.ui_prefs.backdrop_mode = BackdropMode::Acrylic;
        assert!(!app.glass_appearance_for_surface(false).shader_chrome());
        app.vibrancy_active = true;
        assert!(!app.glass_appearance_for_surface(true).shader_chrome());
        assert!(app.glass_appearance_for_surface(false).shader_chrome());

        app.glass_off = true;
        assert!(
            !app.glass_appearance_for_surface(false).shader_chrome(),
            "kill switch"
        );
        app.glass_off = false;
        app.ui_prefs.backdrop_mode = BackdropMode::Solid;
        assert!(
            !app.glass_appearance_for_surface(false).shader_chrome(),
            "solid backdrop"
        );
        app.ui_prefs.backdrop_mode = BackdropMode::Acrylic;
        app.system_transparency = false;
        assert!(
            !app.glass_appearance_for_surface(false).shader_chrome(),
            "OS transparency off"
        );
        app.system_transparency = true;
        app.system_high_contrast = true;
        assert!(
            !app.glass_appearance_for_surface(false).shader_chrome(),
            "high contrast"
        );
    }

    fn key_event(key: iced::keyboard::Key) -> iced::Event {
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: iced::keyboard::key::Physical::Unidentified(
                iced::keyboard::key::NativeCode::Unidentified,
            ),
            location: iced::keyboard::Location::Standard,
            modifiers: iced::keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        })
    }

    fn bare_keys() -> Vec<iced::keyboard::Key> {
        use iced::keyboard::Key;
        use iced::keyboard::key::Named;
        vec![
            Key::Named(Named::Space),
            Key::Character("[".into()),
            Key::Character("]".into()),
            Key::Character("z".into()),
            Key::Character("?".into()),
        ]
    }

    fn click_focusable(ui: &mut PersistentUi, app: &mut WalloraApp, id: &Id) {
        use iced::mouse::{Button, Event as MouseEvent};
        let bounds = scrollable_free_focusable_bounds(app, ui.size, id);
        let point = bounds.center();
        let _ = ui.step(
            app,
            point,
            &[
                iced::Event::Mouse(MouseEvent::CursorMoved { position: point }),
                iced::Event::Mouse(MouseEvent::ButtonPressed(Button::Left)),
                iced::Event::Mouse(MouseEvent::ButtonReleased(Button::Left)),
            ],
        );
    }

    fn scrollable_free_focusable_bounds(
        app: &WalloraApp,
        size: Size,
        target: &Id,
    ) -> iced::Rectangle {
        use iced::advanced::layout::{self, Layout};
        use iced::advanced::renderer::Headless;
        use iced::advanced::widget::Tree;
        use iced::advanced::widget::operation::{Focusable, Operation};
        use iced::{Font, Pixels};
        struct Find(Id, Option<iced::Rectangle>);
        impl Operation for Find {
            fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
                visit(self);
            }
            fn focusable(&mut self, id: Option<&Id>, b: iced::Rectangle, _s: &mut dyn Focusable) {
                if id == Some(&self.0) {
                    self.1 = Some(b);
                }
            }
        }
        let renderer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("tiny-skia"),
            ))
            .unwrap();
        let mut ui = app.view();
        let mut tree = Tree::new(&ui);
        let node =
            ui.as_widget_mut()
                .layout(&mut tree, &renderer, &layout::Limits::new(Size::ZERO, size));
        let mut find = Find(target.clone(), None);
        ui.as_widget_mut()
            .operate(&mut tree, Layout::new(&node), &renderer, &mut find);
        find.1
            .unwrap_or_else(|| panic!("{target:?} is not in the view"))
    }

    /// Feeds each bare key through the real widget tree, then through the keyboard subscription
    /// the way the runtime does for events no widget captured.
    fn press_bare_keys_with_real_input(ui: &mut PersistentUi, app: &mut WalloraApp) {
        let point = iced::Point::new(10.0, 10.0);
        for key in bare_keys() {
            let event = key_event(key);
            let (statuses, mut messages) = ui.step_status(app, point, std::slice::from_ref(&event));
            if statuses.first() == Some(&iced::event::Status::Ignored)
                && let Some(message) = app_keyboard_event(
                    event,
                    iced::event::Status::Ignored,
                    iced::window::Id::unique(),
                )
            {
                messages.push(message.clone());
                let _ = app.update(message);
            }
        }
    }

    /// With a modal sheet open and the pointer having cleared every button's focus (buttons do not
    /// take focus on click), bare keys must not reach the page beneath, and `?` may only close
    /// Shortcut Help. Unapplied filter edits survive.
    #[test]
    fn bare_keys_never_leak_through_modal_sheets_after_a_click_clears_focus() {
        let size = Size::new(1280.0, 800.0);
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        app.ui_prefs.inspector_open = false;
        let _ = app.update(Message::WindowResized(size));
        let _ = app.update(Message::Navigate(Route::Search));
        let _ = deliver_page(
            &mut app,
            GalleryKind::Search,
            1,
            Ok(sample_page(&["a", "b", "c"], 1, 1, None)),
        );
        app.set_gallery_selected(GalleryKind::Search, Some(1));

        // Search Filters sheet with an unapplied edit.
        let _ = app.update(Message::SearchToggleFiltersPanel);
        assert_eq!(app.active_overlay, Some(ActiveOverlay::SearchFilters));
        let mut ui = PersistentUi::new(size);
        click_focusable(&mut ui, &mut app, &Id::new("search-modal-cat-anime"));
        let draft_before = app.search_filters_draft.clone().expect("draft");
        assert_ne!(
            draft_before.filters.categories,
            app.search.controller.filters().categories,
            "the click edited the draft"
        );
        press_bare_keys_with_real_input(&mut ui, &mut app);
        assert_eq!(app.active_overlay, Some(ActiveOverlay::SearchFilters));
        assert_eq!(app.route, Route::Search);
        assert_eq!(
            app.search_filters_draft
                .as_ref()
                .map(|d| d.filters.categories),
            Some(draft_before.filters.categories),
            "an unapplied draft survives bare keys"
        );
        let _ = app.update(Message::DismissOverlay);

        // Shortcut Help: `?` closes it, other bare keys do nothing.
        let _ = app.update(Message::OpenShortcutHelp);
        assert_eq!(app.active_overlay, Some(ActiveOverlay::ShortcutHelp));
        let _ = app.update(Message::BareShortcut(BareShortcut::StepNext));
        let _ = app.update(Message::BareShortcut(BareShortcut::QuickLook));
        assert_eq!(app.active_overlay, Some(ActiveOverlay::ShortcutHelp));
        assert_eq!(app.route, Route::Search);
        let _ = app.update(Message::BareShortcut(BareShortcut::Help));
        assert_eq!(app.active_overlay, None);

        // Compact menu: bare `?` is ignored, but its explicit Keyboard Shortcuts action works.
        let _ = app.update(Message::WindowResized(Size::new(500.0, 400.0)));
        let _ = app.update(Message::ToggleCompactMenu);
        assert_eq!(app.active_overlay, Some(ActiveOverlay::CompactMenu));
        let _ = app.update(Message::BareShortcut(BareShortcut::Help));
        assert_eq!(app.active_overlay, Some(ActiveOverlay::CompactMenu));
        let _ = app.update(Message::OpenShortcutHelp);
        assert_eq!(app.active_overlay, Some(ActiveOverlay::ShortcutHelp));
        let _ = app.update(Message::DismissOverlay);

        // Detail with a sheet open: [ ] Z and Space leave the wallpaper and view alone.
        let _ = app.update(Message::WindowResized(size));
        let _ = app.update(Message::GalleryOpenTile {
            kind: GalleryKind::Search,
            index: 1,
        });
        assert_eq!(app.route, Route::Detail(WallpaperId::new("b")));
        let _ = app.update(Message::OpenShortcutHelp);
        for key in [
            BareShortcut::StepPrev,
            BareShortcut::StepNext,
            BareShortcut::ActualPixels,
            BareShortcut::QuickLook,
        ] {
            let _ = app.update(Message::BareShortcut(key));
        }
        assert_eq!(app.route, Route::Detail(WallpaperId::new("b")));
        assert!(!app.detail_actual_pixels);
        // With no sheet the same keys act normally.
        let _ = app.update(Message::DismissOverlay);
        let _ = app.update(Message::BareShortcut(BareShortcut::ActualPixels));
        assert!(app.detail_actual_pixels);
    }

    fn accept_inspector_picker(app: &mut WalloraApp, id: &WallpaperId, path: PathBuf) -> u64 {
        assert!(matches!(
            app.inspector_download(id),
            DetailDownloadView::PickingLocation
        ));
        let DetailDownloadState::PickingLocation { op_id, .. } =
            app.detail.as_ref().unwrap().download
        else {
            panic!("expected picker");
        };
        let _ = app.update(Message::DetailSavePathPicked {
            op_id,
            scope: app.session.scope(),
            id: id.clone(),
            path: Some(path),
        });
        let DetailDownloadState::Downloading { op_id, .. } = app.detail.as_ref().unwrap().download
        else {
            panic!("expected pending download");
        };
        op_id
    }

    #[test]
    fn inspector_save_outcomes_survive_toasts_and_late_background_results() {
        use iced::advanced::widget::operation::focusable;
        use iced::keyboard::{Key, key::Named};
        use iced_runtime::user_interface::UserInterface;

        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let size = Size::new(1320.0, 840.0);
        app.ui_prefs.reduce_motion = Some(true);
        let _ = app.update(Message::WindowResized(size));
        let _ = app.update(Message::ToggleInspector);
        assert!(app.layout.inspector_docked);
        let _ = app.ensure_route_loaded(Route::Home);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["a", "b"], 1, 1, None)),
        );
        let mut ui = PersistentUi::new(size);
        let save = Id::new("inspector-save");
        let scope = app.session.scope();
        let (a, b) = (WallpaperId::new("a"), WallpaperId::new("b"));
        let path = paths.0.local_dir.join("wall.jpg");
        let renamed = paths.0.local_dir.join("wall (1).jpg");
        let partial = paths.0.local_dir.join("b.part");

        // Dispatch real clicks, but never poll the native picker or download tasks.
        app.set_gallery_selected(GalleryKind::Home, Some(0));
        click_focusable(&mut ui, &mut app, &save);
        let first = accept_inspector_picker(&mut app, &a, path.clone());
        assert!(matches!(
            app.inspector_download(&b),
            DetailDownloadView::Idle
        ));
        app.set_gallery_selected(GalleryKind::Home, Some(1));
        click_focusable(&mut ui, &mut app, &save);
        let second = accept_inspector_picker(&mut app, &b, path.clone());
        let _ = app.update(Message::DetailDownloadProgress {
            op_id: first,
            scope: scope.clone(),
            id: a.clone(),
            bytes_written: 321,
            total_bytes: None,
        });
        assert!(matches!(
            app.inspector_download(&a),
            DetailDownloadView::Downloading {
                bytes_written: 321,
                total_bytes: None,
                ..
            }
        ));
        assert!(matches!(
            app.inspector_download(&b),
            DetailDownloadView::Downloading {
                bytes_written: 0,
                ..
            }
        ));
        let failure = Message::DetailDownloadFinished {
            op_id: second,
            scope: scope.clone(),
            id: b.clone(),
            result: Err(DownloadError::DiskFull {
                detail: String::new(),
                part_path: Some(partial.clone()),
            }),
        };
        let _ = app.update(failure.clone());
        assert!(
            app.detail.is_none(),
            "failure must not trigger an automatic retry"
        );
        let expire = hud_ticket(&mut app, HudSource::Toast, HudPhase::Expire);
        // Reduce Motion is on: the expiry removes the toast with no fade step.
        let _ = app.update(Message::HudTimer(expire));
        assert!(app.toast.is_none());
        assert!(matches!(app.inspector_download(&b),
            DetailDownloadView::Failed { message, part_path: Some(p) }
                if message.contains("disk space") && p == partial
        ));

        // Wallpaper A completes later. B must retain its own visible failure and manual retry.
        let _ = app.update(Message::DetailDownloadFinished {
            op_id: first,
            scope: scope.clone(),
            id: a.clone(),
            result: Ok(DownloadOutcome {
                path: renamed.clone(),
                bytes_written: 1234,
                dimensions: (1920, 1080),
                collision_renamed: true,
            }),
        });
        assert!(matches!(app.inspector_download(&a),
            DetailDownloadView::Saved { path, collision_renamed: true, .. } if path == renamed
        ));
        assert!(matches!(
            app.inspector_download(&b),
            DetailDownloadView::Failed { .. }
        ));

        // Enter on the same Save control reopens the native picker. A stale completion doesn't
        // replace it, and cancelling the retry is not another failure.
        let cache = ui.cache.take().unwrap();
        let mut built = UserInterface::build(app.view(), size, cache, &mut ui.renderer);
        built.operate(&ui.renderer, &mut focusable::focus::<()>(save));
        ui.cache = Some(built.into_cache());
        let _ = ui.step(
            &mut app,
            iced::Point::ORIGIN,
            &[key_event(Key::Named(Named::Enter))],
        );
        let _ = app.update(failure.clone());
        assert!(matches!(
            app.inspector_download(&b),
            DetailDownloadView::PickingLocation
        ));
        let DetailDownloadState::PickingLocation { op_id, .. } =
            app.detail.as_ref().unwrap().download
        else {
            panic!("expected a new picker");
        };
        let _ = app.update(Message::DetailSavePathPicked {
            op_id,
            scope: scope.clone(),
            id: b.clone(),
            path: None,
        });
        assert!(matches!(
            app.inspector_download(&b),
            DetailDownloadView::Idle
        ));
        assert!(app.detail.is_none() && app.background_saves.is_empty());

        sign_in(&mut app, "fixture");
        let _ = app.update(failure);
        for id in [&a, &b] {
            assert!(matches!(
                app.inspector_download(id),
                DetailDownloadView::Idle
            ));
        }
        assert!(!path.exists() && !renamed.exists() && !partial.exists());
    }

    #[test]
    fn inspector_save_invalid_source_recovers_without_leaving_a_hidden_detail() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.ensure_route_loaded(Route::Home);
        let mut page = sample_page(&["bad"], 1, 1, None);
        page.data[0].path = "not a URL".into();
        let _ = deliver_page(&mut app, GalleryKind::Home, 1, Ok(page));
        app.set_gallery_selected(GalleryKind::Home, Some(0));

        // Only inject picker results: the native dialog and downloader are never polled.
        let _ = app.update(Message::DetailDownloadOriginal);
        let DetailDownloadState::PickingLocation { op_id, .. } =
            app.detail.as_ref().unwrap().download
        else {
            panic!("expected native picker");
        };
        let _ = app.update(Message::DetailSavePathPicked {
            op_id,
            scope: app.session.scope(),
            id: WallpaperId::new("bad"),
            path: Some(paths.0.local_dir.join("bad.jpg")),
        });
        assert!(app.detail.is_none(), "failed Inspector save leaked Detail");
        assert!(matches!(
            app.inspector_download(&WallpaperId::new("bad")),
            DetailDownloadView::Failed { .. }
        ));
        assert_eq!(app.route, Route::Home);
    }

    /// An Inspector save must not leave an invisible Detail state behind that swallows Copy Link
    /// feedback, marks every other tile "Saving…" or outlives a cancelled or finished save.
    #[test]
    fn inspector_save_leaves_no_hidden_detail_state_behind() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let size = Size::new(1320.0, 840.0);
        app.ui_prefs.inspector_open = true;
        let _ = app.update(Message::WindowResized(size));
        let _ = app.ensure_route_loaded(Route::Home);
        let _ = deliver_page(
            &mut app,
            GalleryKind::Home,
            1,
            Ok(sample_page(&["a", "b"], 1, 1, None)),
        );
        app.set_gallery_selected(GalleryKind::Home, Some(0));

        // Start a save from the Inspector: the dialog is pending on tile `a`.
        let _ = app.update(Message::DetailDownloadOriginal);
        let detail = app.detail.as_ref().expect("headless detail while picking");
        assert!(matches!(
            detail.download,
            DetailDownloadState::PickingLocation { .. }
        ));
        assert_eq!(app.route, Route::Home);

        // Copy Link reports through the visible toast, not hidden Detail feedback.
        let _ = app.update(Message::DetailCopyLink {
            target: DetailCopyTarget::Page,
            url: "https://wallhaven.cc/w/a".into(),
        });
        assert!(app.toast.is_some(), "copy confirmation is visible");
        assert!(app.detail.as_ref().unwrap().copy_feedback.is_none());

        // Another selected tile is not "busy" because tile `a` is saving, and Save original on it
        // never silently does nothing: the pending dialog is explained instead.
        app.set_gallery_selected(GalleryKind::Home, Some(1));
        app.toast = None;
        let _ = app.update(Message::DetailDownloadOriginal);
        assert!(app.toast.is_some(), "second save explains the open dialog");
        assert!(matches!(
            app.detail.as_ref().map(|d| (&d.wallpaper_id, &d.download)),
            Some((id, DetailDownloadState::PickingLocation { .. })) if id.as_str() == "a"
        ));

        // Cancelling the native dialog drops the headless state.
        let (op_id, scope) = match &app.detail.as_ref().unwrap().download {
            DetailDownloadState::PickingLocation { op_id, scope, .. } => (*op_id, scope.clone()),
            _ => panic!("expected the pending Save dialog"),
        };
        let _ = app.update(Message::DetailSavePathPicked {
            op_id,
            scope,
            id: WallpaperId::new("a"),
            path: None,
        });
        assert!(
            app.detail.is_none(),
            "cancelled Inspector save leaves no state"
        );
        assert_eq!(app.route, Route::Home);
    }

    /// "Clear filters" resets only the filters; the toolbar "Clear" still resets everything.
    #[test]
    fn empty_state_clear_filters_keeps_the_query() {
        let paths = TestPaths::new();
        let mut app = test_app(&paths);
        let _ = app.update(Message::Navigate(Route::Search));
        let _ = app.update(Message::SearchQueryChanged("mountains".into()));
        let _ = app.update(Message::SearchToggleCategory(Category::Anime));
        let _ = app.update(Message::SearchSubmit);
        let defaults = DiscoveryFilters::from_defaults(&app.session.browse_defaults());
        assert_ne!(*app.search.controller.filters(), defaults);

        let task = app.update(Message::SearchClearFilters);
        assert!(task.units() > 0, "filters changed, so the gallery reloads");
        assert_eq!(*app.search.controller.filters(), defaults);
        assert_eq!(app.search_query_input, "mountains", "typed query is kept");
        assert_eq!(
            app.search.controller.query_for_page(1).q.as_deref(),
            Some("mountains"),
            "committed terms are kept"
        );

        // Nothing to clear: no reload, and the empty-state button stays hidden.
        assert_eq!(app.update(Message::SearchClearFilters).units(), 0);
        let _ = app.view();

        // The toolbar Clear resets the query as well.
        let _ = app.update(Message::SearchToggleCategory(Category::Anime));
        let _ = app.update(Message::SearchSubmit);
        let _ = app.update(Message::SearchClear);
        assert!(app.search_query_input.is_empty());
    }
}
