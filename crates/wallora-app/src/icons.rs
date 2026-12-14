use iced::widget::svg;
use iced::{Color, Element, Length};

/// Consistent outline vector icons across the Wallora interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Sparkles,
    Artwork,
    Shuffle,
    Search,
    Folder,
    Lock,
    Globe,
    User,
    Sliders,
    Gear,
    SidebarLeft,
    InspectorRight,
    ChevronLeft,
    ChevronRight,
    Copy,
    Check,
    ExternalLink,
    AspectFill,
    AspectFit,
    ZoomIn,
    ZoomOut,
    ActualSize,
    Refresh,
    Close,
    WifiOff,
    Keyboard,
    TrafficClose,
    TrafficMinimize,
    TrafficZoom,
    TrafficRestore,
    TrafficPlus,
}

impl Icon {
    #[cfg(test)]
    pub const ALL: [Self; 31] = [
        Self::Sparkles,
        Self::Artwork,
        Self::Shuffle,
        Self::Search,
        Self::Folder,
        Self::Lock,
        Self::Globe,
        Self::User,
        Self::Sliders,
        Self::Gear,
        Self::SidebarLeft,
        Self::InspectorRight,
        Self::ChevronLeft,
        Self::ChevronRight,
        Self::Copy,
        Self::Check,
        Self::ExternalLink,
        Self::AspectFill,
        Self::AspectFit,
        Self::ZoomIn,
        Self::ZoomOut,
        Self::ActualSize,
        Self::Refresh,
        Self::Close,
        Self::WifiOff,
        Self::Keyboard,
        Self::TrafficClose,
        Self::TrafficMinimize,
        Self::TrafficZoom,
        Self::TrafficRestore,
        Self::TrafficPlus,
    ];

    pub const fn svg_bytes(self) -> &'static [u8] {
        // Feather supplies settings, shuffle, chevron-left, chevron-right, and x.
        // Copy and the zoom icons also share Feather geometry. See THIRD_PARTY.md.
        match self {
            Self::Sparkles => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l1.9 5.2L19 10l-5.1 1.8L12 17l-1.9-5.2L5 10l5.1-1.8L12 3z"/><path d="M19 15l.9 2.1L22 18l-2.1.9L19 21l-.9-2.1L16 18l2.1-.9L19 15z"/></svg>"##,
            Self::Artwork => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M3 16l6-5 4 4 3-3 5 4"/><circle cx="15" cy="8" r="1"/></svg>"##,
            Self::Shuffle => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><polyline points="16 3 21 3 21 8"/><line x1="4" y1="20" x2="21" y2="3"/><polyline points="21 16 21 21 16 21"/><line x1="15" y1="15" x2="21" y2="21"/><line x1="4" y1="4" x2="9" y2="9"/></svg>"##,
            Self::Search => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="7"/><line x1="20" y1="20" x2="16.2" y2="16.2"/></svg>"##,
            Self::Folder => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6a2 2 0 0 1 2-2h4.6l2 2.5H19a2 2 0 0 1 2 2v9.5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6z"/></svg>"##,
            Self::Lock => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="11" width="16" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/></svg>"##,
            Self::Globe => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><ellipse cx="12" cy="12" rx="4" ry="9"/><line x1="3.5" y1="9" x2="20.5" y2="9"/><line x1="3.5" y1="15" x2="20.5" y2="15"/></svg>"##,
            Self::User => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="8" r="4"/><path d="M5 20a7 7 0 0 1 14 0"/></svg>"##,
            Self::Sliders => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><line x1="4" y1="7" x2="20" y2="7"/><circle cx="9" cy="7" r="2.2"/><line x1="4" y1="17" x2="20" y2="17"/><circle cx="15" cy="17" r="2.2"/></svg>"##,
            Self::Gear => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.08a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.08a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>"##,
            Self::SidebarLeft => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2.5"/><line x1="9.5" y1="4" x2="9.5" y2="20"/></svg>"##,
            Self::InspectorRight => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2.5"/><line x1="14.5" y1="4" x2="14.5" y2="20"/></svg>"##,
            Self::ChevronLeft => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 18 9 12 15 6"/></svg>"##,
            Self::ChevronRight => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 18 15 12 9 6"/></svg>"##,
            Self::Copy => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>"##,
            Self::Check => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><polyline points="5 13 10 18 19 7"/></svg>"##,
            Self::ExternalLink => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M14 4h6v6"/><line x1="10" y1="14" x2="20" y2="4"/><path d="M20 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h4"/></svg>"##,
            Self::AspectFill => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="5" width="18" height="14" rx="2"/><polyline points="7 14 11 10 17 16"/></svg>"##,
            Self::AspectFit => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4" width="18" height="16" rx="2"/><rect x="6.5" y="7.5" width="11" height="9" rx="1"/></svg>"##,
            Self::ZoomIn => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="7"/><line x1="20" y1="20" x2="16.2" y2="16.2"/><line x1="11" y1="8" x2="11" y2="14"/><line x1="8" y1="11" x2="14" y2="11"/></svg>"##,
            Self::ZoomOut => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="7"/><line x1="20" y1="20" x2="16.2" y2="16.2"/><line x1="8" y1="11" x2="14" y2="11"/></svg>"##,
            Self::ActualSize => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 4 20 4 20 9"/><polyline points="9 20 4 20 4 15"/><line x1="20" y1="4" x2="14" y2="10"/><line x1="4" y1="20" x2="10" y2="14"/></svg>"##,
            Self::Refresh => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M20 11a8 8 0 1 0-2.3 5.6"/><polyline points="20 4 20 11 13 11"/></svg>"##,
            Self::Close => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><line x1="6" y1="6" x2="18" y2="18"/><line x1="18" y1="6" x2="6" y2="18"/></svg>"##,
            Self::WifiOff => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><line x1="3" y1="3" x2="21" y2="21"/><path d="M8.5 16.5a5 5 0 0 1 7 0"/><path d="M5 12.5a10 10 0 0 1 5.2-2.6"/><path d="M15.8 10.6A10 10 0 0 1 19 12.5"/><circle cx="12" cy="19.5" r="0.8"/></svg>"##,
            Self::Keyboard => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="5.5" width="19" height="13" rx="2.5"/><line x1="6.5" y1="9.5" x2="6.5" y2="9.5"/><line x1="10" y1="9.5" x2="10" y2="9.5"/><line x1="13.5" y1="9.5" x2="13.5" y2="9.5"/><line x1="17" y1="9.5" x2="17" y2="9.5"/><line x1="7" y1="14.5" x2="17" y2="14.5"/></svg>"##,
            // macOS window-control glyphs: filled outlines in an 85.4 unit box that equals the disc,
            // so the SVG is drawn at the disc size. Close, minimize and zoom paths are the measured
            // Big Sur..Tahoe outlines; restore (triangle tips toward the centre) and plus (Option)
            // follow the same stroke weight (7.1 units = 1 px at a 12 px disc) and corner radii.
            // Minimize and plus sit 3 units (half a pixel) above the disc centre so their 1 px
            // bars land on one pixel row at 100% scale instead of straddling two.
            Self::TrafficClose => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 85.4 85.4" fill="#FFFFFF"><path d="m22.5 57.8 35.3-35.3c1.4-1.4 3.6-1.4 5 0l.1.1c1.4 1.4 1.4 3.6 0 5l-35.3 35.3c-1.4 1.4-3.6 1.4-5 0l-.1-.1c-1.3-1.4-1.3-3.6 0-5z"/><path d="m27.6 22.5 35.3 35.3c1.4 1.4 1.4 3.6 0 5l-.1.1c-1.4 1.4-3.6 1.4-5 0l-35.3-35.3c-1.4-1.4-1.4-3.6 0-5l.1-.1c1.4-1.3 3.6-1.3 5 0z"/></svg>"##,
            Self::TrafficMinimize => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 85.4 85.4" fill="#FFFFFF"><path d="m17.8 36.1h49.9c1.9 0 3.5 1.6 3.5 3.5v.1c0 1.9-1.6 3.5-3.5 3.5h-49.9c-1.9 0-3.5-1.6-3.5-3.5v-.1c0-1.9 1.5-3.5 3.5-3.5z"/></svg>"##,
            Self::TrafficZoom => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 85.4 85.4" fill="#FFFFFF"><path d="m31.2 20.8h26.7c3.6 0 6.5 2.9 6.5 6.5v26.7zm23.2 43.7h-26.8c-3.6 0-6.5-2.9-6.5-6.5v-26.8z"/></svg>"##,
            Self::TrafficRestore => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 85.4 85.4" fill="#FFFFFF"><path d="m45.2 21.2v15.2c0 2.1 1.7 3.8 3.8 3.8h15.2z"/><path d="m40.2 64.2v-15.2c0-2.1-1.7-3.8-3.8-3.8h-15.2z"/></svg>"##,
            Self::TrafficPlus => br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 85.4 85.4" fill="#FFFFFF"><rect x="18.3" y="36.09" width="42.7" height="7.12" rx="3.56"/><rect x="36.09" y="18.3" width="7.12" height="42.7" rx="3.56"/></svg>"##,
        }
    }
}

pub fn icon<'a, Message: 'a>(glyph: Icon, size: f32, color: Color) -> Element<'a, Message> {
    svg::Svg::new(svg::Handle::from_memory(glyph.svg_bytes()))
        .width(Length::Fixed(size))
        .height(Length::Fixed(size))
        .style(move |_theme, _status| svg::Style { color: Some(color) })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renew_review_feather_assets_include_upstream_license() {
        let notices = include_str!("../../../THIRD_PARTY.md");
        let feather = notices
            .split("## Feather icons")
            .nth(1)
            .expect("Feather notice");
        let feather = feather.split("\n## ").next().unwrap();
        assert!(feather.contains("Copyright (c) 2013-2023 Cole Bemis"));
        assert!(feather.contains("Permission is hereby granted"));
        assert!(feather.contains("THE SOFTWARE IS PROVIDED \"AS IS\""));
        assert!(feather.contains("settings"));
    }

    #[test]
    fn all_icons_have_valid_utf8_svg_markup() {
        for glyph in Icon::ALL {
            let text = std::str::from_utf8(glyph.svg_bytes()).expect("UTF-8 SVG bytes");
            assert!(text.starts_with("<svg"), "{glyph:?} missing <svg header");
            assert!(text.ends_with("</svg>"), "{glyph:?} missing </svg> footer");
        }
    }
}
