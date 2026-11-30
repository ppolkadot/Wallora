//! Core domain models and contracts.

pub mod account;
pub mod collection;
pub mod query_builder;
pub mod search;
pub mod wallpaper;

pub use account::{
    AccountId, AccountRecord, BackdropMode, BrowseDefaults, CacheCapError, CredentialError,
    CredentialStore, DEFAULT_CACHE_CAP_BYTES, DEFAULT_TILE_TARGET_WIDTH_PX,
    DEFAULT_UI_SCALE_PERCENT, HARD_MAX_CACHE_CAP_BYTES, IdentityCheckOutcome,
    InMemoryCredentialStore, LocalPreferences, MAX_TILE_TARGET_WIDTH_PX, MAX_UI_SCALE_PERCENT,
    MIN_TILE_TARGET_WIDTH_PX, MIN_UI_SCALE_PERCENT, ProxyConfig, ProxyError, SecretString,
    SessionKind, SessionScope, UiPreferences, UserSettings, UsernameVerification,
    WALLHAVEN_SETTINGS_URL, validate_cache_cap_preference, validate_username,
};
pub use collection::CollectionSummary;
pub use query_builder::{
    FileType, QueryBuilder, QueryToken, QueryTokenError, SearchTerms, parse_tokens,
};
pub use search::{
    AspectRatio, CategoryMask, Dimensions, PurityMask, QueryEcho, RequestPriority, SearchMeta,
    SearchPage, SearchQuery, SortOrder, Sorting, TopRange,
};
pub use wallpaper::{Avatar, Category, Purity, Tag, Thumbs, Uploader, Wallpaper, WallpaperId};
