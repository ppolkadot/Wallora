# Wallora compositor patch

This is the MIT-licensed iced_wgpu 0.14.0 crate from crates.io (upstream Iced commit 3997291f318a8bc06fa522f5579836fb3feb94df; registry checksum ff144a999b0ca0f8a10257934500060240825c42e950ec0ebee9c8ae30561c13). Original MIT license from the matching Iced release is included. Only `src/window/compositor.rs`, `src/lib.rs` and `src/primitive.rs` are modified (see Backdrop capture below). No desktop capture takes place: only Wallora's own frame is ever read.

On Windows, prefer DX12 on the default adapter path, request wgpu's DirectComposition visual (the normal HWND presentation path advertises opaque alpha only) and select premultiplied blending for the Iced framebuffer. Explicit WGPU_BACKEND and WGPU_DX12_PRESENTATION_SYSTEM choices are respected. If a default DX12 adapter cannot initialize, try the remaining backends. The application must still verify the actual surface alpha and DWM acceptance; neither a transparent window flag nor this patch proves a working desktop material. Other platforms keep their upstream defaults. Remove the patch when upgrading to an Iced version that exposes equivalent compositor configuration.

The patched compositor exposes the exact format-independent alpha contract written after surface.configure; an unconfigured or software-only renderer returns None. The application does not infer transparency from logs.

## Backdrop capture (in-app blur of floating overlays)

Iced 0.14 gives a custom primitive only a `TextureView` of the frame, which cannot be copied. The patch adds the smallest plumbing for an overlay to blur what Wallora has already drawn behind it:

- `src/window/compositor.rs`: `configure_surface` adds `COPY_SRC` to the surface usage when `surface.get_capabilities(adapter).usages` offers it, and records the result; `frame_capture_supported()` reports it (false until a surface is configured, and under tiny-skia, which never reaches this code). `present` hands the frame's `wgpu::Texture` to the renderer for the duration of that frame only when capture is supported.
- `src/lib.rs`: `Renderer` holds `frame_texture: Option<wgpu::Texture>` (set through `set_frame_texture`, also set around `screenshot()` so headless GPU tests see it) and passes it to primitives that need their own render pass.
- `src/primitive.rs`: `Primitive::render_with_frame(&self, pipeline, encoder, frame: Option<&Texture>, target, clip_bounds)`, defaulting to `render`, so existing primitives are unaffected. Primitives are drawn between render passes in layer order, so everything in earlier layers is already in the frame.

`crates/wallora-app/src/widgets/backdrop_blur.rs` implements the primitive (copy region, three dual Kawase downsamples and upsamples, rounded-mask composite). It runs only in frames that draw an overlay. A surface without `COPY_SRC`, tiny-skia, High Contrast, Solid mode and Windows transparency off all keep the opaque tint. Remove these changes when upgrading to an Iced version that exposes the frame texture or a backdrop primitive.
