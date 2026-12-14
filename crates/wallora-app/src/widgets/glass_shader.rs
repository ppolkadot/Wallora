//! Native DWM material surfaces. All client chrome is drawn using ordinary Iced quads.
//! No desktop capture, simulated refraction, shader widget, or per-panel GPU state.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer::{self, Quad};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, mouse, overlay};
use iced::widget::{Space, container};
use iced::{Background, Border, Color, Element, Event, Length, Rectangle, Shadow, Size, Vector};

use crate::theme::{GlassAppearance, glass, hc, palette};
use crate::widgets::backdrop_blur::BlurPrimitive;

fn opaque_or_unknown(mode: Option<iced_wgpu::wgpu::CompositeAlphaMode>) -> bool {
    use iced_wgpu::wgpu::CompositeAlphaMode as A;
    !matches!(mode, Some(A::PreMultiplied | A::PostMultiplied))
}

/// No logging dependency: only the compositor's successfully configured native surface counts.
pub fn surface_alpha_opaque() -> bool {
    opaque_or_unknown(iced_wgpu::window::compositor::configured_alpha_mode())
}

/// Kill switch for the whole shader chrome (`WALLORA_GLASS_OFF=1`).
pub fn glass_disabled_by_env() -> bool {
    std::env::var_os("WALLORA_GLASS_OFF").is_some_and(|v| v != "0" && !v.is_empty())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassCtx {
    pub appearance: GlassAppearance,
    /// Floating overlays may blur the frame behind them: a GPU surface that can be read back,
    /// in `Glass` mode. Everything else (tiny-skia, High Contrast, Solid mode, Windows
    /// transparency off) keeps the opaque tint.
    pub backdrop_blur: bool,
}

impl GlassCtx {
    pub fn new(appearance: GlassAppearance) -> Self {
        Self {
            appearance,
            backdrop_blur: false,
        }
    }

    /// Enables the in-app backdrop blur when the appearance allows it and `capture` says the
    /// surface can be read back.
    pub fn with_backdrop_blur(mut self, capture: bool) -> Self {
        self.backdrop_blur = capture
            && !self.appearance.high_contrast
            && !self.appearance.is_solid()
            && self.appearance.mode == crate::theme::GlassMode::Glass;
        self
    }
}

fn canvas(appearance: GlassAppearance) -> Color {
    if appearance.is_solid() {
        hc::FACE
    } else {
        Color {
            a: appearance.ambient_alpha(),
            ..palette::CANVAS
        }
    }
}

pub fn ambient_backdrop<'a, Message: 'a>(ctx: GlassCtx) -> Element<'a, Message> {
    container(Space::new().width(Length::Fill).height(Length::Fill))
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style::default().background(canvas(ctx.appearance)))
        .into()
}

pub struct GlassPanel<'a, Message> {
    content: Element<'a, Message>,
    ctx: GlassCtx,
    radius: f32,
    large: bool,
    shadows: glass::Shadows,
    tint: Option<(Color, f32)>,
    opacity: f32,
    min_body_alpha: f32,
    /// Blur reach in logical pixels; only drawn when the context allows it.
    blur: Option<f32>,
    state_key: Option<u64>,
}

/// Content layer overhang so focus rings of edge controls are not clipped by the panel.
const CONTENT_OVERHANG: f32 = 6.0;

pub fn glass_panel<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    ctx: GlassCtx,
) -> GlassPanel<'a, Message> {
    GlassPanel {
        content: content.into(),
        ctx,
        radius: glass::RADIUS_PANEL,
        large: true,
        shadows: glass::SHADOW_PANEL,
        tint: None,
        opacity: 1.0,
        min_body_alpha: 0.0,
        blur: None,
        state_key: None,
    }
}

impl<'a, Message: 'a> GlassPanel<'a, Message> {
    /// Keeps pointer and focus state with the individual notification.
    pub fn state_key(mut self, key: u64) -> Self {
        self.state_key = Some(key);
        self
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius.max(0.0);
        self
    }

    /// Small surfaces use a brighter rim than large ones.
    pub fn large(mut self, large: bool) -> Self {
        self.large = large;
        self
    }

    pub fn shadows(mut self, shadows: glass::Shadows) -> Self {
        self.shadows = shadows;
        self
    }

    /// Blends `color` into the body with `strength` (0..=1) instead of the neutral tint.
    pub fn tint(mut self, color: Color, strength: f32) -> Self {
        self.tint = Some((color, strength.clamp(0.0, 1.0)));
        self
    }

    /// Sheets carry dense text over gallery tiles: the body never gets more transparent than
    /// `alpha`, whatever the look says.
    pub fn min_body_alpha(mut self, alpha: f32) -> Self {
        self.min_body_alpha = alpha.clamp(0.0, 1.0);
        self
    }

    /// Blurs what is behind this panel (a floating overlay over gallery content) by `radius`
    /// logical pixels. Without GPU capture the panel keeps its opaque tint.
    pub fn backdrop_blur(mut self, radius: f32) -> Self {
        self.blur = Some(radius.max(1.0));
        self
    }

    fn blur_active(&self) -> bool {
        self.blur.is_some() && self.ctx.backdrop_blur
    }

    /// Fades the whole panel (body, rim and shadow).
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    // Return the same quad and preblended fill that draw() submits. Tint, base and
    // shadow are not painted as multiple overlays, so the verified DWM alpha is unchanged.
    fn material(&self, bounds: Rectangle) -> (Quad, Color) {
        let radius = self
            .radius
            .min(bounds.width.min(bounds.height) / 2.0)
            .into();
        let appearance = self.ctx.appearance;
        if appearance.is_solid() || appearance.high_contrast {
            return (
                Quad {
                    bounds,
                    border: Border {
                        radius,
                        width: 2.0,
                        color: hc::TEXT,
                    },
                    ..Quad::default()
                },
                hc::FACE,
            );
        }
        let base = if appearance.dwm_active && self.large {
            palette::SIDEBAR
        } else {
            palette::SURFACE
        };
        let base = if let Some((tint, strength)) = self.tint {
            // Mix sRGB tokens before submission, leaving the fill's alpha independent.
            let k = strength.clamp(0.0, 1.0) * tint.a;
            Color::from_rgb(
                base.r + (tint.r - base.r) * k,
                base.g + (tint.g - base.g) * k,
                base.b + (tint.b - base.b) * k,
            )
        } else {
            base
        };
        let opacity = if appearance.dwm_active {
            // A really blurred backdrop lets a dense overlay be lighter than an opaque one.
            let floor = if self.blur_active() {
                self.min_body_alpha.min(glass::BLUR_BODY_ALPHA)
            } else {
                self.min_body_alpha
            };
            glass::NATIVE_PANEL_ALPHA.max(floor)
        } else {
            1.0
        };
        let shadow = Shadow {
            color: Color {
                a: self.shadows.color.a * self.opacity,
                ..self.shadows.color
            },
            ..self.shadows
        };
        (
            Quad {
                bounds,
                border: Border {
                    radius,
                    width: 1.0,
                    color: Color {
                        a: 0.13 * self.opacity,
                        ..Color::WHITE
                    },
                },
                shadow,
                ..Quad::default()
            },
            Color {
                a: opacity * self.opacity,
                ..base
            },
        )
    }
}

impl<'a, Message: 'a> Widget<Message, iced::Theme, iced::Renderer> for GlassPanel<'a, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Option<u64>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(self.state_key)
    }

    // No auxiliary shader child: the single content tree retains focus and scroll state.
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        let key = tree.state.downcast_mut::<Option<u64>>();
        if *key == self.state_key {
            tree.diff_children(&[&self.content]);
        } else {
            *key = self.state_key;
            tree.children[0] = Tree::new(&self.content);
        }
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    // The panel never consumes input: the wrapped content decides everything.
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let draw_content = |renderer: &mut iced::Renderer| {
            if let Some(clip) = bounds.expand(CONTENT_OVERHANG).intersection(viewport) {
                renderer.with_layer(clip, |renderer| {
                    self.content.as_widget().draw(
                        &tree.children[0],
                        renderer,
                        theme,
                        style,
                        layout,
                        cursor,
                        &clip,
                    );
                });
            }
        };
        if bounds.width < 1.0 || bounds.height < 1.0 {
            draw_content(renderer);
            return;
        }
        let (quad, fill) = self.material(bounds);
        if self.blur_active() {
            use iced_wgpu::primitive::Renderer as _;
            let radius = self.blur.unwrap_or(glass::BLUR_RADIUS);
            // Layers draw in creation order and a primitive runs after the quads of its own
            // layer, so the blur gets a layer of its own and the tint and rim a later one.
            if let Some(clip) = bounds.intersection(viewport) {
                renderer.with_layer(clip, |renderer| {
                    renderer.draw_primitive(
                        bounds,
                        BlurPrimitive::new(radius, self.radius, self.opacity),
                    );
                });
            }
            let reach = self.shadows.blur_radius + self.shadows.offset.y.abs() + 2.0;
            if let Some(clip) = bounds.expand(reach).intersection(viewport) {
                renderer.with_layer(clip, |renderer| {
                    renderer.fill_quad(quad, Background::Color(fill));
                });
            }
        } else {
            renderer.fill_quad(quad, Background::Color(fill));
        }
        draw_content(renderer);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: 'a> From<GlassPanel<'a, Message>> for Element<'a, Message> {
    fn from(panel: GlassPanel<'a, Message>) -> Self {
        Element::new(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{GlassInputs, GlassMode};
    use iced::advanced::clipboard::Null as NullClipboard;
    use iced::advanced::renderer::Headless;
    use iced::widget::{Space, button, text};
    use iced::{Font, Pixels, Point, Theme};

    fn glass_ctx(mode: GlassMode, _: bool) -> GlassCtx {
        GlassCtx::new(GlassAppearance::resolve(GlassInputs {
            vibrancy_applied: mode == GlassMode::Glass,
            system_high_contrast: mode == GlassMode::Solid,
            ..GlassInputs::default()
        }))
    }

    #[test]
    fn unconfirmed_or_opaque_modes_never_claim_transparency() {
        use iced_wgpu::wgpu::CompositeAlphaMode as A;
        for mode in [None, Some(A::Auto), Some(A::Opaque), Some(A::Inherit)] {
            assert!(opaque_or_unknown(mode));
        }
        for mode in [A::PreMultiplied, A::PostMultiplied] {
            assert!(!opaque_or_unknown(Some(mode)));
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

    #[test]
    fn submitted_material_keeps_transmission_tint_shadows_and_hc_semantics() {
        let bounds = Rectangle::with_size(Size::new(80.0, 48.0));
        let panel = |mode| {
            glass_panel(Space::new().width(80).height(48), glass_ctx(mode, false))
                .shadows(glass::SHADOW_SHEET)
                .min_body_alpha(glass::HUD_BODY_ALPHA)
                .tint(palette::ERROR_TEXT, glass::TINT_STATUS_STRENGTH)
        };
        let p: GlassPanel<'_, Msg> = panel(GlassMode::Glass);
        let (quad, fill) = p.material(bounds);
        assert_eq!(
            p.children().len(),
            1,
            "only the wrapped content has a widget tree"
        );
        assert_eq!(fill.a, glass::HUD_BODY_ALPHA);
        assert!(fill.r > palette::SIDEBAR.r && fill.r > fill.b);
        assert_eq!(quad.shadow, glass::SHADOW_SHEET);
        let (_, faded) = panel(GlassMode::Glass).opacity(0.5).material(bounds);
        assert_eq!(faded.a, fill.a * 0.5);
        assert_eq!(panel(GlassMode::Frosted).material(bounds).1.a, 1.0);
        let (quad, fill) = panel(GlassMode::Solid).opacity(0.5).material(bounds);
        assert_eq!(fill, hc::FACE);
        assert_eq!(quad.border.color, hc::TEXT);
        assert_eq!(quad.border.width, 2.0);
        assert_eq!(quad.shadow, Shadow::default());
    }

    #[test]
    fn actual_panel_pixels_respond_to_tint_and_hc_has_two_white_border_pixels() {
        use wallora_core::domain::BackdropMode;

        fn render(
            r: &mut iced::Renderer,
            ctx: GlassCtx,
            tint: Color,
            strength: f32,
            clear: Color,
        ) -> Vec<u8> {
            let p: GlassPanel<'_, Msg> = glass_panel(Space::new().width(64).height(40), ctx)
                .radius(0.0)
                .tint(tint, strength);
            let flat = container(Space::new().width(64).height(20))
                .style(crate::theme::reading_tint_style(ctx.appearance.dwm_active));
            let mut element: Element<'_, Msg> = iced::widget::stack![
                ambient_backdrop(ctx),
                container(iced::widget::column![p, flat].spacing(8)).padding(8),
            ]
            .width(80)
            .height(84)
            .into();
            let view = Rectangle::with_size(Size::new(80.0, 84.0));
            let mut tree = Tree::new(&element);
            let node = element.as_widget_mut().layout(
                &mut tree,
                r,
                &layout::Limits::new(Size::ZERO, view.size()),
            );
            r.reset(view);
            element.as_widget().draw(
                &tree,
                r,
                &Theme::Dark,
                &renderer::Style::default(),
                Layout::new(&node),
                mouse::Cursor::Unavailable,
                &view,
            );
            r.screenshot(Size::new(80, 84), 1.0, clear)
        }
        fn rgb(pixels: &[u8], x: usize, y: usize) -> [u8; 3] {
            pixels[4 * (80 * y + x)..][..3].try_into().unwrap()
        }
        let mut renderer = headless_renderer();
        let mut gpu = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("wgpu"),
            ));
        for (renderer, backend) in std::iter::once((&mut renderer, "tiny-skia"))
            .chain(gpu.as_mut().into_iter().map(|r| (r, "wgpu")))
        {
            for backdrop_mode in [BackdropMode::Acrylic, BackdropMode::Mica] {
                let ctx = GlassCtx::new(GlassAppearance::resolve(GlassInputs {
                    backdrop_mode,
                    vibrancy_applied: true,
                    ..GlassInputs::default()
                }));
                // Model black and white DWM pixels so the contrast floor covers both Windows
                // themes without depending on a particular OS tint or desktop wallpaper.
                let dark = render(renderer, ctx, Color::BLACK, 0.0, Color::BLACK);
                let light = render(renderer, ctx, Color::BLACK, 0.0, Color::WHITE);
                let tinted = render(
                    renderer,
                    ctx,
                    palette::ERROR_TEXT,
                    glass::TINT_STATUS_STRENGTH,
                    Color::WHITE,
                );
                for image in [&dark, &light, &tinted] {
                    for y in [24, 64] {
                        let [r, g, b] = rgb(image, 32, y);
                        let surface = Color::from_rgb8(r, g, b);
                        for ink in [palette::TEXT_PRIMARY, palette::TEXT_SECONDARY] {
                            let ratio = crate::theme::tests::contrast_ratio(ink, surface);
                            assert!(
                                ratio >= 4.5,
                                "{backend} {backdrop_mode:?} contrast {ratio:.2}:1 over {surface:?}"
                            );
                        }
                    }
                }
                let transmission = |x| u8::abs_diff(rgb(&light, x, 24)[0], rgb(&dark, x, 24)[0]);
                assert!(transmission(32) > 0);
                assert!(transmission(2) > transmission(32) * 2);
                assert!(rgb(&tinted, 32, 24)[0] > rgb(&light, 32, 24)[0]);
            }
        }
        let high = render(
            &mut renderer,
            glass_ctx(GlassMode::Solid, false),
            Color::WHITE,
            0.8,
            Color::WHITE,
        );
        for x in [0, 7, 10, 32] {
            assert_eq!(rgb(&high, x, 24), [0; 3]);
        }
        for x in [8, 9] {
            assert_eq!(rgb(&high, x, 24), [255; 3]);
        }
    }

    #[test]
    fn panel_content_respects_its_ancestor_clip() {
        let pink = Color::from_rgb8(255, 0, 255);
        let content = container(Space::new())
            .width(120)
            .height(60)
            .style(move |_| container::Style::default().background(pink));
        let mut h = harness(content.into(), glass_ctx(GlassMode::Glass, true));
        let size = Size::new(120, 60);
        let viewport = Rectangle::new(Point::new(20.0, 0.0), Size::new(100.0, 60.0));
        h.renderer
            .reset(Rectangle::with_size(Size::new(120.0, 60.0)));
        h.element.as_widget().draw(
            &h.tree,
            &mut h.renderer,
            &Theme::Dark,
            &renderer::Style::default(),
            Layout::new(&h.node),
            mouse::Cursor::Unavailable,
            &viewport,
        );
        let pixels = h.renderer.screenshot(size, 1.0, palette::CANVAS);
        let pixel = |x: usize| &pixels[(10 * 120 + x) * 4..][..3];
        assert_ne!(pixel(10), [255, 0, 255]);
        assert_eq!(pixel(30), [255, 0, 255]);
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Pressed,
    }

    struct Harness {
        element: Element<'static, Msg>,
        tree: Tree,
        node: layout::Node,
        renderer: iced::Renderer,
    }

    fn harness(content: Element<'static, Msg>, ctx: GlassCtx) -> Harness {
        let renderer = headless_renderer();
        let mut element: Element<'static, Msg> = glass_panel(content, ctx).into();
        let mut tree = Tree::new(&element);
        let node = element.as_widget_mut().layout(
            &mut tree,
            &renderer,
            &layout::Limits::new(Size::ZERO, Size::new(400.0, 300.0)),
        );
        Harness {
            element,
            tree,
            node,
            renderer,
        }
    }

    impl Harness {
        fn send(&mut self, event: Event, cursor: Point) -> (bool, Vec<Msg>) {
            let mut messages = Vec::new();
            let mut shell = Shell::new(&mut messages);
            self.element.as_widget_mut().update(
                &mut self.tree,
                &event,
                Layout::new(&self.node),
                mouse::Cursor::Available(cursor),
                &self.renderer,
                &mut NullClipboard,
                &mut shell,
                &Rectangle::with_size(Size::new(400.0, 300.0)),
            );
            let captured = shell.is_event_captured();
            (captured, messages)
        }

        fn interaction(&self, cursor: Point) -> mouse::Interaction {
            self.element.as_widget().mouse_interaction(
                &self.tree,
                Layout::new(&self.node),
                mouse::Cursor::Available(cursor),
                &Rectangle::with_size(Size::new(400.0, 300.0)),
                &self.renderer,
            )
        }

        fn draw(&mut self) {
            self.element.as_widget().draw(
                &self.tree,
                &mut self.renderer,
                &Theme::Dark,
                &renderer::Style::default(),
                Layout::new(&self.node),
                mouse::Cursor::Available(Point::new(10.0, 10.0)),
                &Rectangle::with_size(Size::new(400.0, 300.0)),
            );
        }
    }

    fn passive_content() -> Element<'static, Msg> {
        Space::new()
            .width(Length::Fixed(200.0))
            .height(Length::Fixed(120.0))
            .into()
    }

    #[test]
    fn glass_panel_over_passive_content_swallows_nothing() {
        let mut h = harness(passive_content(), glass_ctx(GlassMode::Glass, true));
        let inside = Point::new(50.0, 50.0);
        for event in [
            Event::Mouse(mouse::Event::CursorMoved { position: inside }),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x: 0.0, y: -1.0 },
            }),
        ] {
            let (captured, messages) = h.send(event.clone(), inside);
            assert!(!captured, "{event:?} must pass through the glass");
            assert!(messages.is_empty());
        }
        assert_eq!(h.interaction(inside), mouse::Interaction::None);
    }

    #[test]
    fn glass_panel_still_delivers_clicks_to_its_content() {
        let content: Element<'static, Msg> = button(text("go"))
            .width(Length::Fixed(200.0))
            .height(Length::Fixed(120.0))
            .on_press(Msg::Pressed)
            .into();
        let mut h = harness(content, glass_ctx(GlassMode::Glass, true));
        let inside = Point::new(50.0, 50.0);
        let (captured, _) = h.send(
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            inside,
        );
        assert!(captured, "the button captures its own press");
        let (_, messages) = h.send(
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            inside,
        );
        assert_eq!(messages, vec![Msg::Pressed]);
        assert_eq!(h.interaction(inside), mouse::Interaction::Pointer);
    }

    #[test]
    fn glass_panel_draws_in_every_mode_without_a_gpu() {
        for mode in [GlassMode::Glass, GlassMode::Frosted, GlassMode::Solid] {
            let mut h = harness(passive_content(), glass_ctx(mode, true));
            h.draw();
        }
        // A collapsed (zero sized) panel draws nothing and does not divide by zero.
        let mut collapsed = harness(
            Space::new()
                .width(Length::Fixed(0.0))
                .height(Length::Fixed(0.0))
                .into(),
            glass_ctx(GlassMode::Glass, true),
        );
        collapsed.draw();
    }

    #[test]
    fn ambient_backdrop_is_a_plain_canvas_under_high_contrast() {
        // Solid mode swaps the shader for a flat container, so nothing animates.
        let element: Element<'static, Msg> = ambient_backdrop(glass_ctx(GlassMode::Solid, true));
        assert_eq!(element.as_widget().size().width, Length::Fill);
        let element: Element<'static, Msg> = ambient_backdrop(glass_ctx(GlassMode::Glass, true));
        assert_eq!(element.as_widget().size().height, Length::Fill);
    }
    #[test]
    fn backdrop_blur_needs_glass_mode_and_a_readable_surface() {
        let ctx =
            |mode: GlassMode, capture: bool| glass_ctx(mode, false).with_backdrop_blur(capture);
        assert!(ctx(GlassMode::Glass, true).backdrop_blur);
        assert!(
            !ctx(GlassMode::Glass, false).backdrop_blur,
            "tiny-skia or no COPY_SRC"
        );
        assert!(
            !ctx(GlassMode::Frosted, true).backdrop_blur,
            "Solid mode / transparency off"
        );
        assert!(!ctx(GlassMode::Solid, true).backdrop_blur, "high contrast");
        let high_contrast = GlassCtx::new(GlassAppearance {
            high_contrast: true,
            ..GlassAppearance::resolve(GlassInputs {
                vibrancy_applied: true,
                ..GlassInputs::default()
            })
        })
        .with_backdrop_blur(true);
        assert!(!high_contrast.backdrop_blur);
    }

    #[test]
    fn blurred_overlays_are_lighter_but_keep_aa_over_the_brightest_tile() {
        let bounds = Rectangle::with_size(Size::new(80.0, 48.0));
        let sheet = |ctx: GlassCtx| -> GlassPanel<'_, Msg> {
            glass_panel(Space::new().width(80).height(48), ctx)
                .tint(glass::SHEET_TINT, glass::SHEET_TINT_STRENGTH)
                .min_body_alpha(glass::SHEET_BODY_ALPHA)
                .backdrop_blur(glass::BLUR_RADIUS)
        };
        let base = glass_ctx(GlassMode::Glass, false);
        let (_, plain) = sheet(base).material(bounds);
        let (_, blurred) = sheet(base.with_backdrop_blur(true)).material(bounds);
        assert_eq!(plain.a, glass::SHEET_BODY_ALPHA);
        assert_eq!(blurred.a, glass::BLUR_BODY_ALPHA);
        // Pure white blurred tiles under the body tint: text keeps AA.
        let under = Color::WHITE;
        let surface = Color::from_rgb(
            blurred.r * blurred.a + under.r * (1.0 - blurred.a),
            blurred.g * blurred.a + under.g * (1.0 - blurred.a),
            blurred.b * blurred.a + under.b * (1.0 - blurred.a),
        );
        for ink in [palette::TEXT_PRIMARY, palette::TEXT_SECONDARY] {
            assert!(
                crate::theme::tests::contrast_ratio(ink, surface) >= 4.5,
                "{ink:?} over blurred white"
            );
        }
    }

    /// The real widget on the GPU renderer: with blur on, a hard edge behind the panel turns
    /// into a gradient under its body; with blur off it stays hard.
    #[test]
    fn gpu_panel_blurs_what_is_behind_it_only_when_enabled() {
        let Some(mut renderer) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                Font::default(),
                Pixels(16.0),
                Some("wgpu"),
            ))
        else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        let mut draw = |blur: bool| -> Vec<u8> {
            let ctx = glass_ctx(GlassMode::Glass, false).with_backdrop_blur(blur);
            let half = |color: Color| {
                container(Space::new())
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(move |_| container::Style::default().background(color))
            };
            let backdrop = iced::widget::row![half(Color::BLACK), half(Color::WHITE)];
            let panel: GlassPanel<'_, Msg> = glass_panel(Space::new().width(80).height(60), ctx)
                .radius(8.0)
                .min_body_alpha(0.0)
                .backdrop_blur(glass::BLUR_RADIUS);
            let mut element: Element<'_, Msg> = iced::widget::stack![
                backdrop,
                container(Element::from(panel)).center(Length::Fill)
            ]
            .width(160)
            .height(80)
            .into();
            let view = Rectangle::with_size(Size::new(160.0, 80.0));
            let mut tree = Tree::new(&element);
            let node = element.as_widget_mut().layout(
                &mut tree,
                &renderer,
                &layout::Limits::new(Size::ZERO, view.size()),
            );
            renderer.reset(view);
            element.as_widget().draw(
                &tree,
                &mut renderer,
                &Theme::Dark,
                &renderer::Style::default(),
                Layout::new(&node),
                mouse::Cursor::Unavailable,
                &view,
            );
            renderer.screenshot(Size::new(160, 80), 1.0, Color::BLACK)
        };
        let sharp = draw(false);
        let soft = draw(true);
        let red = |p: &[u8], x: usize, y: usize| p[(y * 160 + x) * 4] as i32;
        // Sample the black/white edge (x = 80) inside the panel (x 40..120, y 10..70).
        let (above_sharp, below_sharp) = (red(&sharp, 76, 40), red(&sharp, 84, 40));
        let (above_soft, below_soft) = (red(&soft, 76, 40), red(&soft, 84, 40));
        assert!(
            (below_sharp - above_sharp).abs() > (below_soft - above_soft).abs() + 10,
            "blur should shrink the edge contrast: sharp {above_sharp}/{below_sharp} soft {above_soft}/{below_soft}"
        );
    }
}
