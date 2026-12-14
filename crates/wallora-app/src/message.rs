use std::fmt;
use std::path::PathBuf;
use std::time::Instant;

use iced::{Size, window};
use wallora_core::domain::{
    AccountId, BackdropMode, Category, Purity, SessionScope, SortOrder, Sorting, TopRange,
    Wallpaper, WallpaperId,
};
use wallora_core::provider::ProviderError;
use wallora_core::services::cache::{CacheError, CacheStats};
use wallora_core::services::{
    AccountRefreshPayload, CollectionItemsResponse, CollectionListResponse,
    DetailUnsupportedAction, DownloadError, DownloadOutcome, ImagePipelineError, PageResponse,
    SignInError, SignInProbe, SiteGapAction, TagMetadataResponse, UnsupportedFeature,
};

use crate::hud::{HudSource, HudTicket};
use crate::widgets::gallery_grid::GridKey;
use crate::widgets::scroll_chain::ScrollRequest;
use crate::widgets::thumbnail::LoadedThumbnail;

/// Top-level navigation destinations in the shell.
/// Bare (unmodified) keys that act on the page beneath any modal sheet. They arrive from the
/// keyboard subscription only, so a modal sheet can swallow them while explicit buttons keep
/// working.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BareShortcut {
    /// `Space`: open or close Quick Look.
    QuickLook,
    /// `[`: previous wallpaper in Detail.
    StepPrev,
    /// `]`: next wallpaper in Detail.
    StepNext,
    /// `Z`: toggle 1:1 pixels in Detail.
    ActualPixels,
    /// `?`: keyboard shortcut help.
    Help,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Route {
    #[default]
    Home,
    Search,
    Collections,
    Tag(u64),
    Uploader(String),
    Detail(WallpaperId),
    Account,
    Settings,
}

impl Route {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Home => "Browse",
            Self::Search => "Search",
            Self::Collections => "Collections",
            Self::Tag(_) => "Tag",
            Self::Uploader(_) => "Uploader",
            Self::Detail(_) => "Wallpaper Detail",
            Self::Account => "Account",
            Self::Settings => "Settings",
        }
    }
}

/// Identifies which discovery gallery a shared message targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GalleryKind {
    Home,
    Search,
    Collections,
    Tag,
    Uploader,
}

/// Identifies which detail URL was copied to the clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailCopyTarget {
    Page,
    Original,
    Short,
}

impl DetailCopyTarget {
    pub fn label(self) -> &'static str {
        match self {
            Self::Page => "page URL",
            Self::Original => "original image URL",
            Self::Short => "short URL",
        }
    }
}

/// UI selection state for the local proxy preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProxyModeChoice {
    #[default]
    System,
    Direct,
    Manual,
}

impl ProxyModeChoice {
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System proxy",
            Self::Direct => "Direct (no proxy)",
            Self::Manual => "Manual proxy",
        }
    }
}

#[derive(Clone)]
pub enum Message {
    Navigate(Route),
    SettingsJump(&'static str),
    SettingsScrolled,
    SettingsSectionVisible(&'static str),
    UsernameChanged(String),
    ApiKeyChanged(String),
    SubmitSignIn,
    SignInProbeFinished {
        op_id: u64,
        result: Result<SignInProbe, SignInError>,
    },
    RefreshAccount {
        reverify: bool,
    },
    AccountRefreshFinished {
        op_id: u64,
        payload: AccountRefreshPayload,
    },
    SignOut,
    SwitchAccount(AccountId),
    SwitchToGuest,
    ProxyModeSelected(ProxyModeChoice),
    ProxyUrlChanged(String),
    ApplyProxy,
    OpenUpstreamSettings,
    CacheCapInputChanged(String),
    ApplyCacheCap,
    CacheCapApplied {
        op_id: u64,
        cap_bytes: u64,
        result: Result<(), CacheError>,
    },
    RefreshCacheStats,
    CacheStatsLoaded(Result<CacheStats, CacheError>),

    // Discovery (Home)
    HomeSelectLatest,
    HomeSelectToplist,
    HomeSelectRandom,
    HomeSelectTopRange(TopRange),
    HomeToggleSiteGaps,
    /// Short windows fold secondary route controls behind one disclosure.
    ToggleCompactOptions,

    // Search & filter bar
    SearchQueryChanged(String),
    SearchSubmit,
    SearchClear,
    /// Empty-state "Clear filters": resets the filters and keeps the typed query.
    SearchClearFilters,
    SearchToggleFiltersPanel,
    SearchToggleCategory(Category),
    SearchTogglePurity(Purity),
    SearchSelectSorting(Sorting),
    SearchSelectOrder(SortOrder),
    SearchSelectTopRange(TopRange),
    SearchAtleastChanged(String),
    SearchResolutionsChanged(String),
    SearchRatiosChanged(String),
    SearchColorsChanged(String),
    SearchOpenSimilarWallpaperHandOff(WallpaperId),

    // Shared gallery & thumbnails
    GalleryRefresh(GalleryKind),
    GalleryRetry(GalleryKind),
    GallerySelectTile {
        kind: GalleryKind,
        index: usize,
    },
    GalleryOpenTile {
        kind: GalleryKind,
        index: usize,
    },
    GalleryOpenQuickLook,
    /// A bare key pressed with no focused widget; ignored while a modal sheet is open.
    BareShortcut(BareShortcut),
    GalleryHoverEnter {
        kind: GalleryKind,
        index: usize,
    },
    GalleryHoverExit {
        kind: GalleryKind,
        index: usize,
    },
    GalleryScrolled {
        kind: GalleryKind,
        offset_y: f32,
        viewport_width: f32,
        viewport_height: f32,
        content_height: f32,
    },
    DiscoveryPageLoaded {
        kind: GalleryKind,
        response: Box<PageResponse>,
    },
    ThumbnailLoaded {
        kind: GalleryKind,
        /// Request attempt id; must match the tile's in-flight entry to be applied.
        attempt: u64,
        generation: u64,
        scope: SessionScope,
        id: WallpaperId,
        result: Result<LoadedThumbnail, ImagePipelineError>,
    },
    RetryThumbnail {
        kind: GalleryKind,
        id: WallpaperId,
    },
    OpenUnsupportedFeature(UnsupportedFeature),
    OpenSiteGap(SiteGapAction),
    WindowOpened(window::Id),
    WindowVibrancyApplied(bool),
    WindowResized(Size),
    WindowMaximizedChanged {
        id: window::Id,
        maximized: bool,
    },
    WindowRescaled(window::Id),
    WindowCloseRequested,
    WindowMinimizeRequested,
    WindowToggleMaximizeRequested,
    WindowDragStart,
    WindowDragResize(window::Direction),
    TrafficLightsHover(bool),
    /// The OS DPI scale factor of the window's monitor.
    WindowScaleFactor(f32),
    /// The window closed through any path (custom or native controls).
    WindowClosed,
    /// Debounced persist of the live tile width; applied only if `generation` is still latest.
    PersistTileTargetWidth(u64),
    /// Explicitly requests the next page of a gallery (footer "Load more").
    GalleryLoadMore(GalleryKind),
    /// The bare `I` keyboard shortcut; ignored while an overlay is open.
    InspectorShortcut,
    /// Retries the Inspector metadata fetch for the selected wallpaper after a failure.
    InspectorRetryMetadata,
    /// The OS window gained (`true`) or lost (`false`) activation; traffic lights grey out.
    WindowActivated(bool),
    ToggleSidebar,
    ToggleInspector,
    SetInspectorVisible(bool),
    SetTileTargetWidth(u16),
    AdjustTileTargetWidth(i16),
    /// A wheel notch that no widget under the pointer consumed (page gutter, header, Detail
    /// preview, status pill, a nested scroller already at its limit). The app forwards it to the
    /// active page's own scrollable so the wheel never goes dead over part of the page.
    PageWheel(iced::mouse::ScrollDelta),
    SetTileFitMode(bool),
    ToggleAlwaysShowMeta(bool),
    SetUiScalePercent(u16),
    AdjustUiScalePercent(i16),
    ResetUiScale,
    SetBackdropMode(BackdropMode),
    ToggleReduceMotion(bool),
    ResetReduceMotionToSystem,
    CopyDiagnosticPath(String),
    FocusNext,
    FocusPrevious,
    FocusSearchShortcut,
    OpenSpotlight,
    SpotlightQueryChanged(String),
    SpotlightInsertToken(&'static str),
    SpotlightSubmit,
    OpenShortcutHelp,
    ToggleWallhavenHub,
    DismissNotice,
    DismissToast,
    /// PageUp, PageDown, Home or End that no widget used: ease the active page.
    PageScrollKey(ScrollRequest),
    /// Wakes the UI so a freshly delivered scroll request starts on the next frame.
    ScrollKick,
    /// A HUD lifetime timer fired. Stale tickets (replaced, held or restarted) are ignored.
    HudTimer(HudTicket),
    /// The pointer entered or left a HUD message; the message never expires while hovered.
    HudHover(HudSource, u64, bool),
    /// Keyboard focus entered or left a HUD message's dismiss control.
    HudFocus(HudSource, u64, bool),
    /// A pointer press may have moved focus away from a HUD message; re-read it.
    HudFocusRecheck,
    AnimationTick(Instant),
    EscapePressed {
        captured: bool,
    },
    ToggleCompactMenu,
    DismissOverlay,
    RuntimeGalleryKey(GridKey),
    GalleryFocusChecked {
        kind: GalleryKind,
        key: GridKey,
        gallery_focused: bool,
    },

    // Search visual presets
    SearchPresetResolution(String),
    SearchPresetRatio(String),
    SearchPresetColor(String),
    SearchRemoveAtleast,
    SearchRemoveResolution(String),
    SearchRemoveRatio(String),
    SearchRemoveColor,

    // Wallpaper detail, Quick Look theater & original download
    DetailBack,
    DetailStepPrev,
    DetailStepNext,
    DetailToggleActualPixels,
    DetailToggleWebTools,
    DetailSearchColor(String),
    DetailRetryMetadata,
    DetailMetadataLoaded {
        op_id: u64,
        scope: SessionScope,
        id: WallpaperId,
        result: Box<Result<Wallpaper, ProviderError>>,
    },
    InspectorMetadataLoaded {
        op_id: u64,
        scope: SessionScope,
        id: WallpaperId,
        result: Box<Result<Wallpaper, ProviderError>>,
    },
    DetailPreviewLoaded {
        op_id: u64,
        scope: SessionScope,
        id: WallpaperId,
        fallback_used: bool,
        result: Result<LoadedThumbnail, ImagePipelineError>,
    },
    DetailBackdropBlurReady {
        op_id: u64,
        scope: SessionScope,
        id: WallpaperId,
        handle: iced::widget::image::Handle,
    },
    DetailRetryPreview,
    DetailSelectTag {
        id: u64,
        name: String,
    },
    DetailSelectUploader(String),
    DetailMoreLikeThis(WallpaperId),
    DetailCopyLink {
        target: DetailCopyTarget,
        url: String,
    },
    DetailOpenHandOff(DetailUnsupportedAction),
    DetailOpenTagModerationHandOff,
    DetailDownloadOriginal,
    DetailSavePathPicked {
        op_id: u64,
        scope: SessionScope,
        id: WallpaperId,
        path: Option<PathBuf>,
    },
    DetailDownloadProgress {
        op_id: u64,
        scope: SessionScope,
        id: WallpaperId,
        bytes_written: u64,
        total_bytes: Option<u64>,
    },
    DetailDownloadFinished {
        op_id: u64,
        scope: SessionScope,
        id: WallpaperId,
        result: Result<DownloadOutcome, DownloadError>,
    },
    DetailCancelDownload,
    DetailOpenFavoriteHandOff,

    // Collections (read-only)
    CollectionsSelectOwn(u64),
    CollectionsUsernameChanged(String),
    CollectionsLoadUser,
    CollectionsRetryUserList,
    CollectionsUserListLoaded(Box<CollectionListResponse>),
    CollectionsSelectUserCollection(u64),
    CollectionsTogglePurity(Purity),
    CollectionsItemsPageLoaded(Box<CollectionItemsResponse>),
    CollectionsOpenManageHandOff,

    // Tag detail & listing
    TagBack,
    TagRetryMetadata,
    TagMetadataLoaded(Box<TagMetadataResponse>),
    TagPageLoaded(Box<PageResponse>),
    TagTogglePurity(Purity),
    TagSelectSorting(Sorting),
    TagSelectOrder(SortOrder),
    TagSelectTopRange(TopRange),
    TagSearchThisTag,
    TagOpenDirectoryHandOff,

    // Uploader uploads & profile hand-offs
    UploaderBack,
    UploaderPageLoaded(Box<PageResponse>),
    UploaderTogglePurity(Purity),
    UploaderSelectSorting(Sorting),
    UploaderSelectOrder(SortOrder),
    UploaderSelectTopRange(TopRange),
    UploaderViewPublicCollections,
    UploaderSearchUploads,
    UploaderOpenProfileHandOff,
}

impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Navigate(route) => f.debug_tuple("Navigate").field(route).finish(),
            Self::SettingsJump(id) => f.debug_tuple("SettingsJump").field(id).finish(),
            Self::SettingsScrolled => f.write_str("SettingsScrolled"),
            Self::SettingsSectionVisible(id) => {
                f.debug_tuple("SettingsSectionVisible").field(id).finish()
            }
            Self::UsernameChanged(u) => f.debug_tuple("UsernameChanged").field(u).finish(),
            // Never log raw API key input.
            Self::ApiKeyChanged(_) => f.write_str("ApiKeyChanged(\"***\")"),
            Self::SubmitSignIn => f.write_str("SubmitSignIn"),
            Self::SignInProbeFinished { op_id, result } => f
                .debug_struct("SignInProbeFinished")
                .field("op_id", op_id)
                .field("result", result)
                .finish(),
            Self::RefreshAccount { reverify } => f
                .debug_struct("RefreshAccount")
                .field("reverify", reverify)
                .finish(),
            Self::AccountRefreshFinished { op_id, .. } => f
                .debug_struct("AccountRefreshFinished")
                .field("op_id", op_id)
                .finish(),
            Self::SignOut => f.write_str("SignOut"),
            Self::SwitchAccount(id) => f.debug_tuple("SwitchAccount").field(id).finish(),
            Self::SwitchToGuest => f.write_str("SwitchToGuest"),
            Self::ProxyModeSelected(mode) => {
                f.debug_tuple("ProxyModeSelected").field(mode).finish()
            }
            Self::ProxyUrlChanged(url) => f.debug_tuple("ProxyUrlChanged").field(url).finish(),
            Self::ApplyProxy => f.write_str("ApplyProxy"),
            Self::OpenUpstreamSettings => f.write_str("OpenUpstreamSettings"),
            Self::CacheCapInputChanged(input) => {
                f.debug_tuple("CacheCapInputChanged").field(input).finish()
            }
            Self::ApplyCacheCap => f.write_str("ApplyCacheCap"),
            Self::CacheCapApplied {
                op_id,
                cap_bytes,
                result,
            } => f
                .debug_struct("CacheCapApplied")
                .field("op_id", op_id)
                .field("cap_bytes", cap_bytes)
                .field("result", result)
                .finish(),
            Self::RefreshCacheStats => f.write_str("RefreshCacheStats"),
            Self::CacheStatsLoaded(result) => {
                f.debug_tuple("CacheStatsLoaded").field(result).finish()
            }
            Self::HomeSelectLatest => f.write_str("HomeSelectLatest"),
            Self::HomeSelectToplist => f.write_str("HomeSelectToplist"),
            Self::HomeSelectRandom => f.write_str("HomeSelectRandom"),
            Self::HomeSelectTopRange(range) => {
                f.debug_tuple("HomeSelectTopRange").field(range).finish()
            }
            Self::HomeToggleSiteGaps => f.write_str("HomeToggleSiteGaps"),
            Self::ToggleCompactOptions => f.write_str("ToggleCompactOptions"),
            Self::SearchQueryChanged(q) => f.debug_tuple("SearchQueryChanged").field(q).finish(),
            Self::SearchSubmit => f.write_str("SearchSubmit"),
            Self::SearchClear => f.write_str("SearchClear"),
            Self::SearchClearFilters => f.write_str("SearchClearFilters"),
            Self::SearchToggleFiltersPanel => f.write_str("SearchToggleFiltersPanel"),
            Self::SearchToggleCategory(cat) => {
                f.debug_tuple("SearchToggleCategory").field(cat).finish()
            }
            Self::SearchTogglePurity(purity) => {
                f.debug_tuple("SearchTogglePurity").field(purity).finish()
            }
            Self::SearchSelectSorting(sorting) => {
                f.debug_tuple("SearchSelectSorting").field(sorting).finish()
            }
            Self::SearchSelectOrder(order) => {
                f.debug_tuple("SearchSelectOrder").field(order).finish()
            }
            Self::SearchSelectTopRange(range) => {
                f.debug_tuple("SearchSelectTopRange").field(range).finish()
            }
            Self::SearchAtleastChanged(v) => {
                f.debug_tuple("SearchAtleastChanged").field(v).finish()
            }
            Self::SearchResolutionsChanged(v) => {
                f.debug_tuple("SearchResolutionsChanged").field(v).finish()
            }
            Self::SearchRatiosChanged(v) => f.debug_tuple("SearchRatiosChanged").field(v).finish(),
            Self::SearchColorsChanged(v) => f.debug_tuple("SearchColorsChanged").field(v).finish(),
            Self::SearchOpenSimilarWallpaperHandOff(id) => f
                .debug_tuple("SearchOpenSimilarWallpaperHandOff")
                .field(id)
                .finish(),
            Self::GalleryRefresh(kind) => f.debug_tuple("GalleryRefresh").field(kind).finish(),
            Self::GalleryRetry(kind) => f.debug_tuple("GalleryRetry").field(kind).finish(),
            Self::GallerySelectTile { kind, index } => f
                .debug_struct("GallerySelectTile")
                .field("kind", kind)
                .field("index", index)
                .finish(),
            Self::GalleryOpenTile { kind, index } => f
                .debug_struct("GalleryOpenTile")
                .field("kind", kind)
                .field("index", index)
                .finish(),
            Self::GalleryOpenQuickLook => f.write_str("GalleryOpenQuickLook"),
            Self::BareShortcut(key) => f.debug_tuple("BareShortcut").field(key).finish(),
            Self::GalleryHoverEnter { kind, index } => f
                .debug_struct("GalleryHoverEnter")
                .field("kind", kind)
                .field("index", index)
                .finish(),
            Self::GalleryHoverExit { kind, index } => f
                .debug_struct("GalleryHoverExit")
                .field("kind", kind)
                .field("index", index)
                .finish(),
            Self::GalleryScrolled {
                kind,
                offset_y,
                viewport_width,
                viewport_height,
                content_height,
            } => f
                .debug_struct("GalleryScrolled")
                .field("kind", kind)
                .field("offset_y", offset_y)
                .field("viewport_width", viewport_width)
                .field("viewport_height", viewport_height)
                .field("content_height", content_height)
                .finish(),
            Self::DiscoveryPageLoaded { kind, response } => f
                .debug_struct("DiscoveryPageLoaded")
                .field("kind", kind)
                .field("generation", &response.generation)
                .field("page", &response.page)
                .field("ok", &response.result.is_ok())
                .finish(),
            Self::ThumbnailLoaded {
                kind,
                attempt,
                generation,
                scope,
                id,
                result,
            } => f
                .debug_struct("ThumbnailLoaded")
                .field("kind", kind)
                .field("attempt", attempt)
                .field("generation", generation)
                .field("scope", scope)
                .field("id", id)
                .field("result", result)
                .finish(),
            Self::RetryThumbnail { kind, id } => f
                .debug_struct("RetryThumbnail")
                .field("kind", kind)
                .field("id", id)
                .finish(),
            Self::OpenUnsupportedFeature(feature) => f
                .debug_tuple("OpenUnsupportedFeature")
                .field(feature)
                .finish(),
            Self::OpenSiteGap(action) => f.debug_tuple("OpenSiteGap").field(action).finish(),
            Self::WindowOpened(id) => f.debug_tuple("WindowOpened").field(id).finish(),
            Self::WindowVibrancyApplied(applied) => f
                .debug_tuple("WindowVibrancyApplied")
                .field(applied)
                .finish(),
            Self::WindowResized(size) => f.debug_tuple("WindowResized").field(size).finish(),
            Self::WindowMaximizedChanged { id, maximized } => f
                .debug_struct("WindowMaximizedChanged")
                .field("id", id)
                .field("maximized", maximized)
                .finish(),
            Self::WindowRescaled(id) => f.debug_tuple("WindowRescaled").field(id).finish(),
            Self::WindowCloseRequested => f.write_str("WindowCloseRequested"),
            Self::WindowMinimizeRequested => f.write_str("WindowMinimizeRequested"),
            Self::WindowToggleMaximizeRequested => f.write_str("WindowToggleMaximizeRequested"),
            Self::WindowDragStart => f.write_str("WindowDragStart"),
            Self::WindowDragResize(dir) => f.debug_tuple("WindowDragResize").field(dir).finish(),
            Self::InspectorRetryMetadata => f.write_str("InspectorRetryMetadata"),
            Self::InspectorShortcut => f.write_str("InspectorShortcut"),
            Self::GalleryLoadMore(kind) => f.debug_tuple("GalleryLoadMore").field(kind).finish(),
            Self::WindowClosed => f.write_str("WindowClosed"),
            Self::WindowScaleFactor(factor) => {
                f.debug_tuple("WindowScaleFactor").field(factor).finish()
            }
            Self::PersistTileTargetWidth(generation) => f
                .debug_tuple("PersistTileTargetWidth")
                .field(generation)
                .finish(),
            Self::WindowActivated(active) => {
                f.debug_tuple("WindowActivated").field(active).finish()
            }
            Self::TrafficLightsHover(hovered) => {
                f.debug_tuple("TrafficLightsHover").field(hovered).finish()
            }
            Self::ToggleSidebar => f.write_str("ToggleSidebar"),
            Self::ToggleInspector => f.write_str("ToggleInspector"),
            Self::SetInspectorVisible(visible) => {
                f.debug_tuple("SetInspectorVisible").field(visible).finish()
            }
            Self::SetTileTargetWidth(w) => f.debug_tuple("SetTileTargetWidth").field(w).finish(),
            Self::AdjustTileTargetWidth(d) => {
                f.debug_tuple("AdjustTileTargetWidth").field(d).finish()
            }
            Self::PageWheel(delta) => f.debug_tuple("PageWheel").field(delta).finish(),
            Self::SetTileFitMode(cover) => f.debug_tuple("SetTileFitMode").field(cover).finish(),
            Self::ToggleAlwaysShowMeta(v) => {
                f.debug_tuple("ToggleAlwaysShowMeta").field(v).finish()
            }
            Self::SetUiScalePercent(p) => f.debug_tuple("SetUiScalePercent").field(p).finish(),
            Self::AdjustUiScalePercent(d) => {
                f.debug_tuple("AdjustUiScalePercent").field(d).finish()
            }
            Self::ResetUiScale => f.write_str("ResetUiScale"),
            Self::SetBackdropMode(m) => f.debug_tuple("SetBackdropMode").field(m).finish(),
            Self::ToggleReduceMotion(v) => f.debug_tuple("ToggleReduceMotion").field(v).finish(),
            Self::ResetReduceMotionToSystem => f.write_str("ResetReduceMotionToSystem"),
            Self::CopyDiagnosticPath(p) => f.debug_tuple("CopyDiagnosticPath").field(p).finish(),
            Self::FocusNext => f.write_str("FocusNext"),
            Self::FocusPrevious => f.write_str("FocusPrevious"),
            Self::FocusSearchShortcut => f.write_str("FocusSearchShortcut"),
            Self::OpenSpotlight => f.write_str("OpenSpotlight"),
            Self::SpotlightQueryChanged(q) => {
                f.debug_tuple("SpotlightQueryChanged").field(q).finish()
            }
            Self::SpotlightInsertToken(t) => {
                f.debug_tuple("SpotlightInsertToken").field(t).finish()
            }
            Self::SpotlightSubmit => f.write_str("SpotlightSubmit"),
            Self::OpenShortcutHelp => f.write_str("OpenShortcutHelp"),
            Self::ToggleWallhavenHub => f.write_str("ToggleWallhavenHub"),
            Self::DismissNotice => f.write_str("DismissNotice"),
            Self::DismissToast => f.write_str("DismissToast"),
            Self::PageScrollKey(r) => f.debug_tuple("PageScrollKey").field(r).finish(),
            Self::ScrollKick => f.write_str("ScrollKick"),
            Self::HudTimer(t) => f.debug_tuple("HudTimer").field(t).finish(),
            Self::HudHover(s, id, h) => f
                .debug_tuple("HudHover")
                .field(s)
                .field(id)
                .field(h)
                .finish(),
            Self::HudFocus(s, id, h) => f
                .debug_tuple("HudFocus")
                .field(s)
                .field(id)
                .field(h)
                .finish(),
            Self::HudFocusRecheck => f.write_str("HudFocusRecheck"),
            Self::AnimationTick(at) => f.debug_tuple("AnimationTick").field(at).finish(),
            Self::EscapePressed { captured } => f
                .debug_struct("EscapePressed")
                .field("captured", captured)
                .finish(),
            Self::ToggleCompactMenu => f.write_str("ToggleCompactMenu"),
            Self::DismissOverlay => f.write_str("DismissOverlay"),
            Self::RuntimeGalleryKey(key) => f.debug_tuple("RuntimeGalleryKey").field(key).finish(),
            Self::GalleryFocusChecked {
                kind,
                key,
                gallery_focused,
            } => f
                .debug_struct("GalleryFocusChecked")
                .field("kind", kind)
                .field("key", key)
                .field("gallery_focused", gallery_focused)
                .finish(),
            Self::SearchPresetResolution(v) => {
                f.debug_tuple("SearchPresetResolution").field(v).finish()
            }
            Self::SearchPresetRatio(v) => f.debug_tuple("SearchPresetRatio").field(v).finish(),
            Self::SearchPresetColor(v) => f.debug_tuple("SearchPresetColor").field(v).finish(),
            Self::SearchRemoveAtleast => f.write_str("SearchRemoveAtleast"),
            Self::SearchRemoveResolution(v) => {
                f.debug_tuple("SearchRemoveResolution").field(v).finish()
            }
            Self::SearchRemoveRatio(v) => f.debug_tuple("SearchRemoveRatio").field(v).finish(),
            Self::SearchRemoveColor => f.write_str("SearchRemoveColor"),
            Self::DetailBack => f.write_str("DetailBack"),
            Self::DetailStepPrev => f.write_str("DetailStepPrev"),
            Self::DetailStepNext => f.write_str("DetailStepNext"),
            Self::DetailToggleActualPixels => f.write_str("DetailToggleActualPixels"),
            Self::DetailToggleWebTools => f.write_str("DetailToggleWebTools"),
            Self::DetailSearchColor(c) => f.debug_tuple("DetailSearchColor").field(c).finish(),
            Self::DetailRetryMetadata => f.write_str("DetailRetryMetadata"),
            Self::DetailMetadataLoaded {
                op_id,
                scope,
                id,
                result,
            } => f
                .debug_struct("DetailMetadataLoaded")
                .field("op_id", op_id)
                .field("scope", scope)
                .field("id", id)
                .field("ok", &result.is_ok())
                .finish(),
            Self::InspectorMetadataLoaded {
                op_id,
                scope,
                id,
                result,
            } => f
                .debug_struct("InspectorMetadataLoaded")
                .field("op_id", op_id)
                .field("scope", scope)
                .field("id", id)
                .field("ok", &result.is_ok())
                .finish(),
            Self::DetailPreviewLoaded {
                op_id,
                scope,
                id,
                fallback_used,
                result,
            } => f
                .debug_struct("DetailPreviewLoaded")
                .field("op_id", op_id)
                .field("scope", scope)
                .field("id", id)
                .field("fallback_used", fallback_used)
                .field("result", result)
                .finish(),
            Self::DetailBackdropBlurReady {
                op_id, scope, id, ..
            } => f
                .debug_struct("DetailBackdropBlurReady")
                .field("op_id", op_id)
                .field("scope", scope)
                .field("id", id)
                .finish(),
            Self::DetailRetryPreview => f.write_str("DetailRetryPreview"),
            Self::DetailSelectTag { id, name } => f
                .debug_struct("DetailSelectTag")
                .field("id", id)
                .field("name", name)
                .finish(),
            Self::DetailSelectUploader(username) => f
                .debug_tuple("DetailSelectUploader")
                .field(username)
                .finish(),
            Self::DetailMoreLikeThis(id) => f.debug_tuple("DetailMoreLikeThis").field(id).finish(),
            Self::DetailCopyLink { target, url } => f
                .debug_struct("DetailCopyLink")
                .field("target", target)
                .field("url", url)
                .finish(),
            Self::DetailOpenHandOff(action) => {
                f.debug_tuple("DetailOpenHandOff").field(action).finish()
            }
            Self::DetailOpenTagModerationHandOff => f.write_str("DetailOpenTagModerationHandOff"),
            Self::DetailDownloadOriginal => f.write_str("DetailDownloadOriginal"),
            Self::DetailSavePathPicked {
                op_id,
                scope,
                id,
                path,
            } => f
                .debug_struct("DetailSavePathPicked")
                .field("op_id", op_id)
                .field("scope", scope)
                .field("id", id)
                .field("picked", &path.is_some())
                .finish(),
            Self::DetailDownloadProgress {
                op_id,
                scope,
                id,
                bytes_written,
                total_bytes,
            } => f
                .debug_struct("DetailDownloadProgress")
                .field("op_id", op_id)
                .field("scope", scope)
                .field("id", id)
                .field("bytes_written", bytes_written)
                .field("total_bytes", total_bytes)
                .finish(),
            Self::DetailDownloadFinished {
                op_id,
                scope,
                id,
                result,
            } => f
                .debug_struct("DetailDownloadFinished")
                .field("op_id", op_id)
                .field("scope", scope)
                .field("id", id)
                .field("ok", &result.is_ok())
                .finish(),
            Self::DetailCancelDownload => f.write_str("DetailCancelDownload"),
            Self::DetailOpenFavoriteHandOff => f.write_str("DetailOpenFavoriteHandOff"),
            Self::CollectionsSelectOwn(id) => {
                f.debug_tuple("CollectionsSelectOwn").field(id).finish()
            }
            Self::CollectionsUsernameChanged(username) => f
                .debug_tuple("CollectionsUsernameChanged")
                .field(username)
                .finish(),
            Self::CollectionsLoadUser => f.write_str("CollectionsLoadUser"),
            Self::CollectionsRetryUserList => f.write_str("CollectionsRetryUserList"),
            Self::CollectionsUserListLoaded(response) => f
                .debug_struct("CollectionsUserListLoaded")
                .field("generation", &response.generation)
                .field("username", &response.username)
                .field("ok", &response.result.is_ok())
                .finish(),
            Self::CollectionsSelectUserCollection(id) => f
                .debug_tuple("CollectionsSelectUserCollection")
                .field(id)
                .finish(),
            Self::CollectionsTogglePurity(purity) => f
                .debug_tuple("CollectionsTogglePurity")
                .field(purity)
                .finish(),
            Self::CollectionsItemsPageLoaded(response) => f
                .debug_struct("CollectionsItemsPageLoaded")
                .field("generation", &response.generation)
                .field("page", &response.page)
                .field("ok", &response.result.is_ok())
                .finish(),
            Self::CollectionsOpenManageHandOff => f.write_str("CollectionsOpenManageHandOff"),
            Self::TagBack => f.write_str("TagBack"),
            Self::TagRetryMetadata => f.write_str("TagRetryMetadata"),
            Self::TagMetadataLoaded(response) => f
                .debug_struct("TagMetadataLoaded")
                .field("generation", &response.generation)
                .field("tag_id", &response.tag_id)
                .field("ok", &response.result.is_ok())
                .finish(),
            Self::TagPageLoaded(response) => f
                .debug_struct("TagPageLoaded")
                .field("generation", &response.generation)
                .field("page", &response.page)
                .field("ok", &response.result.is_ok())
                .finish(),
            Self::TagTogglePurity(purity) => {
                f.debug_tuple("TagTogglePurity").field(purity).finish()
            }
            Self::TagSelectSorting(sorting) => {
                f.debug_tuple("TagSelectSorting").field(sorting).finish()
            }
            Self::TagSelectOrder(order) => f.debug_tuple("TagSelectOrder").field(order).finish(),
            Self::TagSelectTopRange(range) => {
                f.debug_tuple("TagSelectTopRange").field(range).finish()
            }
            Self::TagSearchThisTag => f.write_str("TagSearchThisTag"),
            Self::TagOpenDirectoryHandOff => f.write_str("TagOpenDirectoryHandOff"),
            Self::UploaderBack => f.write_str("UploaderBack"),
            Self::UploaderPageLoaded(response) => f
                .debug_struct("UploaderPageLoaded")
                .field("generation", &response.generation)
                .field("page", &response.page)
                .field("ok", &response.result.is_ok())
                .finish(),
            Self::UploaderTogglePurity(purity) => {
                f.debug_tuple("UploaderTogglePurity").field(purity).finish()
            }
            Self::UploaderSelectSorting(sorting) => f
                .debug_tuple("UploaderSelectSorting")
                .field(sorting)
                .finish(),
            Self::UploaderSelectOrder(order) => {
                f.debug_tuple("UploaderSelectOrder").field(order).finish()
            }
            Self::UploaderSelectTopRange(range) => f
                .debug_tuple("UploaderSelectTopRange")
                .field(range)
                .finish(),
            Self::UploaderViewPublicCollections => f.write_str("UploaderViewPublicCollections"),
            Self::UploaderSearchUploads => f.write_str("UploaderSearchUploads"),
            Self::UploaderOpenProfileHandOff => f.write_str("UploaderOpenProfileHandOff"),
        }
    }
}
