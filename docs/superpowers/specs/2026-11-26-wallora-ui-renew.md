# Wallora UI Renew

**Status** Implemented in the `feat/ui-renew` working tree above beta baseline `1aa4257`. Independent re-review and physical Windows checks remain open.

## Implemented behavior

| Area | UI Renew |
| --- | --- |
| Shell | Iced uses Tahoe-inspired custom window chrome, an adaptive sidebar and toolbar, and dark glass surfaces. Settings can restore the native Windows title bar or select Acrylic, Mica, or Solid material. |
| Browse and Detail | The virtualized gallery supports Latest, Toplist, Random, and full Search. The optional inspector previews metadata and actions beside the gallery. Detail opens as Quick Look with adjacent-wallpaper navigation, fit and actual-pixel modes, a native Save dialog, and a back path that restores gallery state. |
| Keyboard | Tab and Shift+Tab traverse focusable controls with a visible ring. The gallery has one Tab stop. Ctrl+K opens Spotlight search and quick actions, Ctrl+F focuses Search, Space toggles Quick Look, and Escape dismisses the active sheet first. |
| Recovery | Failed refreshes retain session-scoped results and thumbnail feedback. Visible pending thumbnails resume under the new request generation. Page 1 must succeed before pagination resumes. A denied Similarity search offers the corresponding Wallhaven page. |

[Shell and routes][shell] · [Palette][theme] · [Beta release evidence][evidence]

## Direction

Make browsing feel like opening a native photo browser. Wallpaper tiles occupy the largest uninterrupted area, with a single row of browse controls that stays in the same place between listings. Titles, data, and the next action supply the visual hierarchy.

The Tahoe shell defaults to a frameless window with custom traffic lights, drag regions, and resize edges. The caption controls remain reachable by mouse and keyboard in the sidebar, inline header, or a dedicated compact row. The aurora shader adds static color-mesh surfaces to placeholders and image context, with gradient fallback and a Solid option. Spotlight handles global search and quick actions. The live inspector docks at 1100 logical px and above when enabled. A single click selects for inspection while the pane is visible and opens Detail when the pane is hidden.

Wallora retains Iced, the native Save dialog, official API routes and queries, account scope boundaries, and labelled website hand-offs. Phase B owns wallpaper control, history, the local library, Ambient and Adaptive modes, optional custom fonts, rotation, tray, and startup. [Initial brief][brief] · [Scope and toolkit decisions][decisions]

### Browse and search

The expanded sidebar groups Browse, Search, Collections, and Wallhaven hand-offs above Account and Settings. The inline header keeps the same core destinations. Below 600 logical px, Settings moves to **Menu** and the custom caption gets its own drag row. Long usernames use an ellipsis in navigation and appear in full on Account. Escape and dismissal return focus to the menu trigger. Deep screens retain navigation and label Back with its destination.

Use the heading **Browse** with **Latest**, **Toplist**, and **Random** as real view controls. Put Toplist's range beside Toplist when selected and use readable range names. Keep the existing paging and Random seed behavior internally. Search has one persistent editable query, one submit action, and the existing syntax and filters. Show category and sort where space permits. Group resolution, ratio, color, order, and other existing filters behind a labelled **Filters** control. A filter panel shows Apply, Clear, and Cancel with explicit draft versus applied values. Compact layouts use a full-width overlay with focus return. Closing it leaves the same scroll and selection unless a new query is applied.

Use row-virtualized image tiles with reserved geometry and a stable reading order. Keep image safety, request cancellation, and source aspect. Avoid stretching thumbnails. A tile gets a short resolution label where available, a selection border, and a distinct keyboard focus outline. Remove the displayed seed from Browse, Search, Tag, and Uploader. Keep it in the Random paging state. Shared layout metrics must drive both Iced view padding and virtualization. Use the actual gallery viewport after gutters, any Collections list, and the scrollbar, then use the same column count and row height for rendering, keyboard movement, and Back scroll calculations. Under **On Wallhaven**, keep the existing destination-labelled hand-offs and the actionable **Open on wallhaven.cc** label. Avoid a second copy in persistent navigation.

### Detail, collections, and preferences

Open Detail as a full route. At wide sizes, put the original-aspect preview beside a narrow information column. At compact sizes, stack the preview and information, and put **Save original** beside the destination-specific Back action. Keep the proposed toolbar above the first scrollable content. The narrow-height check must prove Save remains visible with both long and short destinations. Preserve source and copy actions, tags, uploader navigation, and the native Save dialog. Show **More like this** as a secondary action. On a current matching denial, show “Wallhaven refused this similar search” and the validated wallpaper-page hand-off. A denial on an unrelated search keeps its existing behavior.

Collections uses one list of upstream collections, with labels and counts from the response. Keep **My collections** and public lookup distinct. Show the account or verification prerequisite inline when it gates viewing items. Display upstream names until a per-account Favorites mapping is verified. Tag and Uploader routes reuse the gallery toolbar, title alignment, and back behavior.

Account and Settings use a single labelled form column. Put errors beside the control that can resolve them and keep authentication and sign-out feedback visible. Keep sensitive inputs masked, and keep signing out separate from routine settings. Use the same action labels wherever they recur.

### Tokens and fit

- **Surfaces and text.** The application uses the dark Tahoe palette with canvas `#111116`, raised surface `#282835`, primary ink `#F5F5F7`, and secondary ink `#B2B2BE`. Acrylic and Mica use translucent surfaces when Windows supports them. Solid surfaces provide a fallback.
- **Action, selection, and focus.** Primary actions pair orange `#FF7A1A` with canvas ink. Selected navigation uses a tinted fill and accent outline. The focus wrapper draws a 2 px yellow `#FFD60A` ring with a 2 px canvas gap. Meaningful text, icons, and boundaries have separate contrast checks.
- **Type and spacing.** Segoe UI supplies regular, medium, and semibold weights. The shell uses 14, 18, and 20 logical px horizontal gutters across its three width bands and 8 or 14 logical px vertical gutters depending on height. Controls and artwork align to these guides.
- **Fit and motion.** Expanded starts at 1040 logical px, intermediate at 760, and compact applies below 760. Compact height starts below 480. The 1320 × 840 startup target and 640 × 360 minimum are clamped to the system work area. The user can set interface scale from 90% to 150%. The effective logical viewport drives sidebar and inspector visibility, gallery columns, and keyboard navigation. Gallery placeholders are static. Hover animation follows the Windows preference or the explicit setting.

### Interaction and state

- **Keyboard.** The focus wrapper registers stable IDs through `Widget::operate`, draws the ring, and maps Enter and Space to activation. Tab and Shift+Tab reveal focused controls in scrollable panes. The gallery has one focus stop, with arrow navigation and Enter while it owns focus. Sliders respond to arrow keys when focused. Ctrl+wheel over a gallery changes tile size before the scrollable receives the gesture. Ctrl+F focuses Search, and Escape dismisses an active sheet before returning from Detail. Back restores the query, filters, scroll, and selected wallpaper. Narrator coverage remains a reference-PC check.
- **Loading, empty, and error.** Keep stable tile slots during initial fetch. Use “No wallpapers match” with **Clear filters** when filters exist. On a recoverable request failure, show a short explanation and **Retry**. Distinguish an empty response from a failed request. Keep labels on text fields and place constraints where the user enters data.
- **Offline and rate limit.** Show “Offline. Showing cached wallpapers” only when offline is detected and matching cached content is visible. Warm results stay visible when refresh fails, subject to current session scope. Use distinct text for 429 and a cooldown only if the provider exposes the timing. Clear stale status after a current successful network response. Keep error and action states accessible without color.
- **Save.** Use **Save original**, **Choosing location…**, and **Saving…** for this flow. Show progress only when available. After completion, report the actual filename, including any conflict suffix. Keep the default filename hint near the action and give it secondary ink. Keep a browser hand-off and a native save action distinguishable by label and placement.

## Implementation and release checks

| Step | Work | Check |
| --- | --- | --- |
| A. Release fixes | Wire offline and recovery events in `app.rs` and `cache_host.rs`. Preserve session and request generation checks. Add the context-specific Similarity denial action in the existing Search flow. | Test warm-cache loss and recovery, 429 and auth separation, stale responses, and unrelated 403s. |
| B. Focus and layout spike | Prove the focus wrapper and stable IDs on the header, one labelled form, one virtualized gallery, and one compact overlay. Connect the existing Iced focus operations to the wrapper. | Verify forward and reverse traversal, activation, Escape and Back focus return. Measure the maximized window at 200%. Record what Narrator exposes. |
| C. Shell and views | Tahoe chrome, Spotlight, the live inspector, and shared theme and focus tokens. The logical viewport drives shell and gallery metrics for all routes. | Run format, both Clippy and test lanes, and diff checks. Verify placeholder geometry, scroll cancellation, compact overlays, focus traversal, and inspector breakpoints with fixtures. |
| D. Release validation | Re-run the manual parity checks and measure resize, scroll, and idle redraw on the reference PC. Keep support and signing language tied to the release evidence. | Task 7 remains the release decision. Record current candidate SHA, DPI, platform, GUI behavior, Windows 10 scope, and known limitations. |

## Acceptance tests from the independent review

1. On Search, Tab visits the header, query, Search button, category and sort, Filters, and the gallery in visual order. Shift+Tab reverses that order. Enter on the gallery opens Detail. Escape restores the same query, applied filters, selected ID, scroll, and gallery focus. Repeat with a missing tile and an open overlay to verify both focus fallbacks.
2. At client widths 640, 700, 759, 760, 1039, 1040, and 1280 logical px, compare rendered gallery columns with virtualized rows and keyboard movement. At a 720 × 370 fixture, show at least one full gallery row and keep Save original above the bottom edge in compact Detail. Verify actual reference-PC work-area sizes at all three DPI settings.
3. Verify actual text and background pairs at 4.5:1 or higher and meaningful borders and focus layers at 3:1 or higher. Assert distinct primary, selected, and focused styles. Check selected and focused tiles on light, dark, and amber SFW fixtures. Check that visible text uses readable ink and the active account remains identifiable at compact widths.

## Release verification still open

- On the reference PC, check the initial window and maximize it at 100%, 150%, and 200% scaling. Startup sizing uses the primary display work area and system DPI. Verify this with a fresh Windows session at each reference scale, and record behavior when moving between monitors separately.
- Complete a keyboard-only and Narrator walkthrough on physical Windows. Check focused controls at the scroll limits, and warm-gallery scroll and selection through network loss and recovery.
- Verify the native Save dialog, signed-in and guest parity, and the installer lifecycle. Record the exact candidate and any limitations in the release evidence.

## Shared review inputs

The [UI/UX Pro Max review][ui-ux-pro-max] used its Liquid Glass guidance and desktop checks for focus visibility, pointer target size, text reflow, contrast, reduced motion, and loading and empty states. The following earlier searches informed the original layout proposal.

| Domain | Query | Returned guidance used |
| --- | --- | --- |
| product | `photo gallery portfolio media image browsing creative tool` | Portfolio/Personal, Marketing Agency, Generative Art Platform. Borrow a restrained frame for image content. |
| style | `minimalism dark mode flat editorial image-first` | Dark Mode, Exaggerated Minimalism, Cyberpunk UI. Use a dark frame and visible focus. |
| color | `photography gallery creative dark warm amber` | Photography Studio, Museum/Gallery, Creative Agency. Apply the neutral frame and single action accent using the original Wallora palette. |
| typography | `minimal gallery editorial neutral accessible sans` | Minimal Swiss, Magazine Style, News Editorial. Use the single-family hierarchy with the existing system fallback. |
| ux | `keyboard focus navigation reduced motion loading accessibility virtualization` | Reduced Motion, Keyboard Navigation, Focus States. Translate the interaction checks into Windows and Iced terms. |

Use the original brief, beta release evidence, linked Iced code, and physical Windows checks for release review.

### Original proposal copy review

**Light.** Reviewed the labels, proposed states, layout sketch, and surface rules in plan mode. The repo has no taste override. These checks informed the proposal and identify remaining work for the Iced views.

| Rule | Proposed treatment |
| --- | --- |
| U3/U4/U6 | Replace “More on wallhaven.cc (API gaps)” with “On Wallhaven.” Remove the generic blurb and duplicate list of destinations. Rename “Show links (6)” to “Show links.” Keep capability and account prerequisites where they affect an action. |
| U6/U9/U10 | Hide the displayed Random seed in Browse, Search, Tag, and Uploader. Keep resolution, progress, cooldown, and offline text where driven by real data or state. Use “Cached” for affected thumbnails and previews with the route-level offline message. The offline line depends on Step A. |
| U5/U7/U22 | Change “More like this (like:)” to “More like this.” Remove the redundant “Actions” heading. Keep the syntax examples, visible form labels, default filename, and “Open on wallhaven.cc.” Use “Save original” and keep destination-specific Back labels. |
| U17–U20, U24–U25 | Keep shared alignment guides and a simple type hierarchy. Review actual layouts at narrow and wide sizes. |

[Unslop UI source][unslop]

[brief]: ../../2026-11-17-wallhaven-desktop.md#requirements-baseline
[decisions]: ../../decisions.md
[evidence]: ../../release-gate-evidence.md
[shell]: ../../../crates/wallora-app/src/app.rs
[theme]: ../../../crates/wallora-app/src/theme.rs
[unslop]: https://github.com/felipebasurto/unslop-ui/tree/78cf65d311da128c7f0a9ea25f62731056834251/skills/unslop-ui
[ui-ux-pro-max]: https://github.com/nextlevelbuilder/ui-ux-pro-max-skill/tree/8dcc92c1970fa40d204dcdcce42bda9862371501
