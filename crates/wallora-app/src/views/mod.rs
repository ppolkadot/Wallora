pub mod account;
pub mod collections;
pub mod detail;
pub mod home;
pub mod inspector;
pub mod search;
pub mod settings;
pub mod tag;
pub mod uploader;

use iced::widget::{Id, button, column, container, row, text};
use iced::{Alignment, Element, Length};
use wallora_core::domain::{Purity, PurityMask, SortOrder, Sorting, TopRange};

use crate::message::Message;
use crate::theme::{FONT_MEDIUM, bento_card_style, palette, pill_button_style};
use crate::views::home::ALL_TOP_RANGES;
use crate::views::search::{ALL_SORTINGS, sorting_label};
use crate::widgets::apple_chrome::{SegmentedItem, segmented_control};
use crate::widgets::focus::focusable_button_with_radius;

pub(crate) fn top_range_label(range: TopRange) -> &'static str {
    match range {
        TopRange::OneDay => "1 day",
        TopRange::ThreeDays => "3 days",
        TopRange::OneWeek => "1 week",
        TopRange::OneMonth => "1 month",
        TopRange::ThreeMonths => "3 months",
        TopRange::SixMonths => "6 months",
        TopRange::OneYear => "1 year",
    }
}

pub(crate) struct GalleryFilterBarProps {
    pub prefix: &'static str,
    pub purity: PurityMask,
    pub selectable_purity: PurityMask,
    pub sorting: Sorting,
    pub order: Option<SortOrder>,
    pub top_range: TopRange,
    pub on_toggle_purity: fn(Purity) -> Message,
    pub on_select_sorting: fn(Sorting) -> Message,
    pub on_select_order: fn(SortOrder) -> Message,
    pub on_select_top_range: fn(TopRange) -> Message,
}

pub(crate) fn gallery_filter_bar<'a>(props: GalleryFilterBarProps) -> Element<'a, Message> {
    let prefix = props.prefix;
    let nsfw_label = if props.selectable_purity.nsfw {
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
            Id::from(format!("{prefix}-filter-purity-sfw")),
            button(text("SFW").size(12).font(FONT_MEDIUM))
                .padding([5, 11])
                .style(pill_button_style(props.purity.sfw)),
            Some((props.on_toggle_purity)(Purity::Sfw)),
            8.0,
        ),
        focusable_button_with_radius(
            Id::from(format!("{prefix}-filter-purity-sketchy")),
            button(text("Sketchy").size(12).font(FONT_MEDIUM))
                .padding([5, 11])
                .style(pill_button_style(props.purity.sketchy)),
            Some((props.on_toggle_purity)(Purity::Sketchy)),
            8.0,
        ),
        focusable_button_with_radius(
            Id::from(format!("{prefix}-filter-purity-nsfw")),
            button(text(nsfw_label).size(12).font(FONT_MEDIUM))
                .padding([5, 11])
                .style(pill_button_style(props.purity.nsfw)),
            Some((props.on_toggle_purity)(Purity::Nsfw)),
            8.0,
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    if props.purity.nsfw && !props.selectable_purity.nsfw {
        purity_row = purity_row.push(
            text("Upstream enforces NSFW access for this session.")
                .size(11)
                .color(palette::WARNING),
        );
    }

    let sort_items: Vec<SegmentedItem<'_, Message>> = ALL_SORTINGS
        .into_iter()
        .map(|option| SegmentedItem {
            id: Id::from(format!("{prefix}-filter-sort-{}", option.as_param())),
            label: sorting_label(option),
            icon: None,
            active: props.sorting == option,
            message: (props.on_select_sorting)(option),
        })
        .collect();
    let order_items = vec![
        SegmentedItem {
            id: Id::from(format!("{prefix}-filter-order-desc")),
            label: "Desc",
            icon: None,
            active: props.order.is_none_or(|order| order == SortOrder::Desc),
            message: (props.on_select_order)(SortOrder::Desc),
        },
        SegmentedItem {
            id: Id::from(format!("{prefix}-filter-order-asc")),
            label: "Asc",
            icon: None,
            active: props.order == Some(SortOrder::Asc),
            message: (props.on_select_order)(SortOrder::Asc),
        },
    ];

    let sorting_row = row![
        text("Sort")
            .size(12)
            .font(FONT_MEDIUM)
            .color(palette::TEXT_SECONDARY),
        segmented_control(sort_items, true),
        text("Order")
            .size(12)
            .font(FONT_MEDIUM)
            .color(palette::TEXT_SECONDARY),
        segmented_control(order_items, true),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .wrap()
    .vertical_spacing(6);

    let mut col = column![purity_row.wrap().vertical_spacing(6), sorting_row].spacing(8);

    if props.sorting == Sorting::Toplist {
        let range_items: Vec<SegmentedItem<'_, Message>> = ALL_TOP_RANGES
            .into_iter()
            .map(|option| SegmentedItem {
                id: Id::from(format!("{prefix}-filter-range-{}", option.as_param())),
                label: top_range_label(option),
                icon: None,
                active: option == props.top_range,
                message: (props.on_select_top_range)(option),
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
        col = col.push(range_row);
    }

    container(col)
        .padding([10, 14])
        .width(Length::Fill)
        .style(bento_card_style())
        .into()
}
