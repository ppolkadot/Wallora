# Wallora interface

Wallora borrows the Claws study's hierarchy, not its downloader flows or its web implementation. The native Iced shell uses a navigation rail, an image-led workspace, and a short title bar: Quick search and View. View is the home for tile size, framing, the Inspector and keyboard shortcuts. Graphite glass carries the interface. Claws blue identifies committing actions with readable white text, and Salted Flutters Polaris is bundled under its own license.

## What to keep

- Browse, Search, Collections, Account and Settings remain reachable by keyboard. Wallhaven-only actions remain explicit browser handoffs.
- Gallery cards align in equal columns, with separate captions that keep resolution and rating visible. Search defaults to Relevance when it has terms to rank. Blank and exclusion-only searches default to Latest. The resolution filter accepts a minimum or a list of exact sizes. Closing a filter draft discards its edits.
- Inspector and Detail retain real resolution, file size, Quick Look, metadata and Save original. Views and favorites stay visible but secondary. A retry always goes through the native picker; success means the file was saved.
- Settings is one scroll with a section index, concrete labels and feedback near the affected row. Windows contrast, motion and transparency choices still control the material.
- Neutral content does not get fabricated background color. Glass can still borrow color from the wallpaper. No background animation is required to use any action.

## Check the build

Run the workspace tests with Cargo. To capture five synthetic PNGs into a fresh throwaway folder:

~~~powershell
$env:WALLORA_CAPTURE_DESIGN = (New-Item -ItemType Directory (Join-Path $env:TEMP ([guid]::NewGuid().ToString()))).FullName
cargo test --offline --locked -p wallora-app step_c_acceptance_compact_720x370_pixel_geometry_and_selection_vs_focus_contrast
~~~

The files are `browse-compact.png`, `browse-wide.png`, `view-options-wide.png`, `search-wide.png` and `settings-wide.png`. The fixture checks real Iced layout with a software renderer. It does not verify live DWM glass, monitor scaling, an installed MSI, a Wallhaven account or the native save dialog.

## Check Windows glass

Windows Acrylic and Mica are different materials. Choose **Window material → Acrylic** for a blurred backdrop of the desktop or windows behind Wallora. **Mica** draws from the Windows wallpaper; it does not show live content from the window behind the app. Solid mode, high contrast, disabled Windows transparency or an unconfirmed alpha surface use the opaque fallback. Neither is Apple's Liquid Glass.

The window is always frameless with the macOS-style traffic lights; there is no title-bar setting. Older profiles that still carry the removed `macos_traffic_lights` field load normally and the value is ignored. New profiles default to Acrylic. On Windows 11, hover over the green light for Snap Layouts. Click or use its keyboard focus stop to maximize or restore.

Wallora uses its dark palette in both Windows themes and requests immersive dark chrome from DWM. Text-bearing regions have a tint floor that keeps primary and secondary text at least 4.5:1 over backdrop pixels as bright as white. Chrome contrast tests render the actual quads over black and white for Acrylic and Mica. The gallery canvas and shell gutters transmit 40% of the backdrop through the graphite tint. To see Acrylic clearly, position Wallora across two contrasting backgrounds.

Floating overlays also blur what is behind them inside the app (a dual Kawase blur drawn through the vendored `iced_wgpu` patch, see `vendor/iced_wgpu/WALLORA-PATCH.md`). The blur needs a GPU renderer whose swapchain can be copied; under the software renderer, High Contrast, Solid mode, Reduce transparency or Windows transparency off, overlays use an opaque tint instead. `--probe-glass` prints `frame_capture=true|false` so you can see whether the blur path is available on your machine.

The optional **`--probe-glass`** opens a disposable frameless window, requests Acrylic when the OS permits it, then prints the actual renderer alpha and DWM backdrop/corner readback. It does not read accounts, contact a provider or take a screenshot. A DWM corner setting is a preference; maximized windows retain Windows' own corner behavior.

A release build is a Windows GUI executable: calling it directly at a prompt is not a reliable way to see stdout. In PowerShell, run the following **from the repository root**. Redirecting at process creation provides a real output handle, and waiting prevents reading the report too early:

~~~powershell
cargo build --offline --locked --release -p wallora-app
if ($LASTEXITCODE -ne 0) { throw 'Release build failed.' }
$exe = (Resolve-Path '.\target\release\wallora-app.exe').Path
$report = [IO.Path]::GetTempFileName()
$diagnostics = [IO.Path]::GetTempFileName()
$probe = Start-Process -FilePath $exe -ArgumentList '--probe-glass' -RedirectStandardOutput $report -RedirectStandardError $diagnostics -PassThru -Wait
$line = Select-String -LiteralPath $report -Pattern '^Wallora native material probe:' | Select-Object -First 1
if ($probe.ExitCode -ne 0 -or -not $line) { throw "No confirmed result. Check $diagnostics and $report." }
$line.Line
~~~

For an installed copy, use its `bin\wallora-app.exe` as `$exe` instead. This is a compositor/readback test, not a pixel comparison: `native_eligible=false` or missing readback does not establish working Acrylic. The probe does not switch the saved user preference.

Motion uses the durations and curves in `widgets/motion.rs`: feedback 120 ms, short 150 ms, medium 250 ms, long 350 ms, with exits at 60% of the entrance. Sheets and the View menu grow from their trigger. The sidebar slides open and closed and reverses from its current position on a second toggle. Route changes slide the page in 16 px (mirrored when going back) with a short dim fade. Widgets request frames while they animate. Wheel notches glide over about 150 ms and retarget when the next notch arrives. Touchpad pixel deltas pass straight through. Page Up, Page Down, Home and End glide the page scroller. Reduce Motion and High Contrast land on the final state at once. Tile hover ends when the pointer leaves.

Notices and toasts are timed: information stays 3.5 s, warnings and errors 7 s, then they fade. The timer pauses while the pointer is over the message or keyboard focus is on its dismiss button, and a stale timer is ignored. Reduce Motion removes the message without a fade.
