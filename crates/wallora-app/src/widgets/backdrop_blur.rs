//! Real backdrop blur for floating overlays (View options, Filters, Spotlight, toasts).
//!
//! The vendored `iced_wgpu` (see `vendor/iced_wgpu/WALLORA-PATCH.md`) hands a primitive the
//! texture of the frame being drawn when the surface was created with `COPY_SRC`. This module
//! copies the pixels behind an overlay into a scratch texture, runs a dual Kawase blur
//! (three downsamples, three upsamples) and composites the result back into the frame through a
//! rounded-rectangle mask. The overlay's own tint and rim are ordinary quads drawn afterwards.
//!
//! The work happens only in frames that draw an overlay, which only exist while the overlay is
//! open: no idle redraws, no cost otherwise. Under tiny-skia, High Contrast, Solid mode, Windows
//! transparency off or a surface that cannot be read back, `available` is false and callers draw
//! the opaque tint instead. Nothing here reads the desktop: only Wallora's own frame is sampled.

use std::sync::atomic::{AtomicUsize, Ordering};

use iced::Rectangle;
use iced_wgpu::primitive::{Pipeline, Primitive};
use iced_wgpu::wgpu;

/// Dual Kawase passes in each direction. Three levels reach roughly 20-30 logical pixels.
const LEVELS: usize = 3;
/// Slots kept alive between frames; more overlays than this reallocate their scratch textures.
const KEPT_SLOTS: usize = 4;
/// Resize in 64 px steps, releasing surplus only after a region drops to half capacity.
const CAPACITY_STEP: u32 = 64;
const SCRATCH_TEXTURES: usize = 2 * LEVELS;

/// Whether this process can blur the frame behind an overlay right now.
pub fn available() -> bool {
    iced_wgpu::window::compositor::frame_capture_supported()
}

/// Backdrop blur request for one rounded rectangle.
#[derive(Debug)]
pub struct BlurPrimitive {
    /// Reach in logical pixels.
    radius: f32,
    /// Corner radius of the mask in logical pixels.
    corner: f32,
    /// 0..=1: how much of the blurred backdrop replaces the sharp one (fades with the overlay).
    strength: f32,
    slot: AtomicUsize,
}

impl BlurPrimitive {
    pub fn new(radius: f32, corner: f32, strength: f32) -> Self {
        Self {
            radius: radius.max(1.0),
            corner: corner.max(0.0),
            strength: strength.clamp(0.0, 1.0),
            slot: AtomicUsize::new(usize::MAX),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RectU32 {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

struct Pass {
    /// Texture sampled by this pass; a bind group per pass keeps its own uniforms.
    bind_group: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
}

struct Slot {
    capacity: (u32, u32),
    /// `levels[0]` receives the frame copy, `levels[k]` is `1 / 2^k` of it, then the two
    /// upsampled intermediates.
    textures: Vec<wgpu::Texture>,
    views: Vec<wgpu::TextureView>,
    passes: Vec<Pass>,
    region: RectU32,
    scissor: RectU32,
    active: bool,
}

pub struct BlurPipeline {
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    format: wgpu::TextureFormat,
    slots: Vec<Slot>,
    used: usize,
}

const SHADER: &str = r#"
struct Params {
    a: vec4<f32>, // texel.x, texel.y, offset, 0
    b: vec4<f32>, // mask rect x, y, w, h in region pixels
    c: vec4<f32>, // corner radius, region w, region h, strength
    d: vec4<f32>, // active source w, h, 0, 0
};
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> p: Params;
@group(0) @binding(3) var captured: texture_2d<f32>;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VOut {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    var o: VOut;
    o.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    o.uv = vec2<f32>(x, y);
    return o;
}

fn tap(pixel: vec2<f32>) -> vec4<f32> {
    // Clamp to the last active texel when the allocation is larger than the region.
    let bounded = clamp(pixel, vec2<f32>(0.5), p.d.xy - vec2<f32>(0.5));
    return textureSampleLevel(src, samp, bounded * p.a.xy, 0.0);
}

fn down_taps(uv: vec2<f32>) -> vec4<f32> {
    let q = uv * p.d.xy;
    let h = p.a.z;
    var c = tap(q) * 4.0;
    c += tap(q + vec2<f32>(-h, -h));
    c += tap(q + vec2<f32>(h, -h));
    c += tap(q + vec2<f32>(-h, h));
    c += tap(q + vec2<f32>(h, h));
    return c / 8.0;
}

fn up_taps(uv: vec2<f32>) -> vec4<f32> {
    let q = uv * p.d.xy;
    let h = p.a.z;
    var c = tap(q + vec2<f32>(-h * 2.0, 0.0));
    c += tap(q + vec2<f32>(-h, h)) * 2.0;
    c += tap(q + vec2<f32>(0.0, h * 2.0));
    c += tap(q + vec2<f32>(h, h)) * 2.0;
    c += tap(q + vec2<f32>(h * 2.0, 0.0));
    c += tap(q + vec2<f32>(h, -h)) * 2.0;
    c += tap(q + vec2<f32>(0.0, -h * 2.0));
    c += tap(q + vec2<f32>(-h, -h)) * 2.0;
    return c / 12.0;
}

@fragment
fn fs_down(in: VOut) -> @location(0) vec4<f32> {
    return down_taps(in.uv);
}

@fragment
fn fs_up(in: VOut) -> @location(0) vec4<f32> {
    return up_taps(in.uv);
}

fn sd_round_box(q: vec2<f32>, half_size: vec2<f32>, r: f32) -> f32 {
    let d = abs(q) - half_size + vec2<f32>(r, r);
    return length(max(d, vec2<f32>(0.0, 0.0))) + min(max(d.x, d.y), 0.0) - r;
}

@fragment
fn fs_composite(in: VOut) -> @location(0) vec4<f32> {
    let blurred = up_taps(in.uv);
    let local = in.uv * p.c.yz;
    let half_size = p.b.zw * 0.5;
    let centre = p.b.xy + half_size;
    let r = min(p.c.x, min(half_size.x, half_size.y));
    let d = sd_round_box(local - centre, half_size, r);
    let mask = clamp(0.5 - d, 0.0, 1.0);
    let sharp = textureLoad(captured, vec2<i32>(local), 0);
    // Interpolate premultiplied RGBA once, including alpha.
    return mix(sharp, blurred, mask * p.c.w);
}
"#;

fn extent(w: u32, h: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: w.max(1),
        height: h.max(1),
        depth_or_array_layers: 1,
    }
}

fn texture_size(size: (u32, u32), index: usize) -> (u32, u32) {
    let level = index.min(SCRATCH_TEXTURES - index);
    ((size.0 >> level).max(1), (size.1 >> level).max(1))
}

fn scratch_capacity(current: u32, needed: u32, limit: u32) -> u32 {
    if needed > current || needed <= current / 2 {
        needed.next_multiple_of(CAPACITY_STEP).min(limit)
    } else {
        current
    }
}

impl Pipeline for BlurPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wallora.backdrop_blur.layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("wallora.backdrop_blur.pipeline_layout"),
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("wallora.backdrop_blur.shader"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(SHADER)),
        });
        let make = |label: &'static str, entry: &'static str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        Self {
            down: make("wallora.backdrop_blur.down", "fs_down"),
            up: make("wallora.backdrop_blur.up", "fs_up"),
            composite: make("wallora.backdrop_blur.composite", "fs_composite"),
            layout,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("wallora.backdrop_blur.sampler"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                address_mode_w: wgpu::AddressMode::ClampToEdge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..wgpu::SamplerDescriptor::default()
            }),
            format,
            slots: Vec::new(),
            used: 0,
        }
    }

    fn trim(&mut self) {
        // A new frame starts handing out slots from the first again; idle ones past the cap are
        // dropped so a one-off layout does not pin textures.
        self.used = 0;
        self.slots.truncate(KEPT_SLOTS);
    }
}

impl BlurPipeline {
    fn texture(
        &self,
        device: &wgpu::Device,
        w: u32,
        h: u32,
        usage: wgpu::TextureUsages,
    ) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("wallora.backdrop_blur.level"),
            size: extent(w, h),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage,
            view_formats: &[],
        })
    }

    /// (Re)builds the scratch textures and per-pass bind groups for a capacity.
    fn build_slot(&self, device: &wgpu::Device, region: RectU32, capacity: (u32, u32)) -> Slot {
        // Copy of the frame, then the downsampled and upsampled intermediates.
        let mut textures = Vec::new();
        for i in 0..SCRATCH_TEXTURES {
            let (tw, th) = texture_size(capacity, i);
            let usage = if i == 0 {
                wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING
            } else {
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING
            };
            textures.push(self.texture(device, tw, th, usage));
        }
        let views: Vec<_> = textures
            .iter()
            .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()))
            .collect();
        // Pass k samples texture `sources[k]`: copy -> d1 -> d2 -> d3 -> u2 -> u1 -> composite.
        let passes = (0..SCRATCH_TEXTURES)
            .map(|src| {
                let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("wallora.backdrop_blur.uniforms"),
                    size: 64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("wallora.backdrop_blur.bind_group"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&views[src]),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: uniforms.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&views[0]),
                        },
                    ],
                });
                Pass {
                    bind_group,
                    uniforms,
                }
            })
            .collect();
        Slot {
            capacity,
            textures,
            views,
            passes,
            region,
            scissor: region,
            active: true,
        }
    }
}

fn write_uniforms(queue: &wgpu::Queue, buffer: &wgpu::Buffer, values: [f32; 16]) {
    let mut bytes = [0_u8; 64];
    for (chunk, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(values) {
        *chunk = value.to_ne_bytes();
    }
    queue.write_buffer(buffer, 0, &bytes);
}

/// Physical-pixel geometry of one blur request, split from the GPU work so it can be tested.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Geometry {
    region: RectU32,
    scissor: RectU32,
    /// Mask rectangle relative to `region`, in pixels.
    mask: [f32; 4],
}

fn geometry(bounds: Rectangle, scale: f32, frame: (u32, u32), reach: f32) -> Option<Geometry> {
    let (fw, fh) = (frame.0 as f32, frame.1 as f32);
    let (x0, y0) = ((bounds.x * scale).floor(), (bounds.y * scale).floor());
    let (x1, y1) = (
        ((bounds.x + bounds.width) * scale).ceil(),
        ((bounds.y + bounds.height) * scale).ceil(),
    );
    let clip = |a: f32, b: f32, max: f32| (a.clamp(0.0, max), b.clamp(0.0, max));
    let (sx0, sx1) = clip(x0, x1, fw);
    let (sy0, sy1) = clip(y0, y1, fh);
    if sx1 - sx0 < 1.0 || sy1 - sy0 < 1.0 {
        return None;
    }
    let (rx0, rx1) = clip(x0 - reach, x1 + reach, fw);
    let (ry0, ry1) = clip(y0 - reach, y1 + reach, fh);
    let rect = |a: f32, b: f32, c: f32, d: f32| RectU32 {
        x: a as u32,
        y: b as u32,
        w: (c - a) as u32,
        h: (d - b) as u32,
    };
    Some(Geometry {
        region: rect(rx0, ry0, rx1, ry1),
        scissor: rect(sx0, sy0, sx1, sy1),
        mask: [x0 - rx0, y0 - ry0, x1 - x0, y1 - y0],
    })
}

impl Primitive for BlurPrimitive {
    type Pipeline = BlurPipeline;

    fn prepare(
        &self,
        pipeline: &mut BlurPipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &iced_wgpu::graphics::Viewport,
    ) {
        let index = pipeline.used;
        pipeline.used += 1;
        self.slot.store(index, Ordering::Release);
        if pipeline.slots.len() <= index {
            pipeline.slots.resize_with(index + 1, || Slot {
                capacity: (0, 0),
                textures: Vec::new(),
                views: Vec::new(),
                passes: Vec::new(),
                region: RectU32 {
                    x: 0,
                    y: 0,
                    w: 0,
                    h: 0,
                },
                scissor: RectU32 {
                    x: 0,
                    y: 0,
                    w: 0,
                    h: 0,
                },
                active: false,
            });
        }
        let scale = viewport.scale_factor();
        let physical = viewport.physical_size();
        let reach = (self.radius * scale * 1.5).ceil();
        let Some(geo) = geometry(*bounds, scale, (physical.width, physical.height), reach) else {
            pipeline.slots[index].active = false;
            return;
        };
        let limit = device.limits().max_texture_dimension_2d;
        let current = pipeline.slots[index].capacity;
        let capacity = (
            scratch_capacity(current.0, geo.region.w, limit),
            scratch_capacity(current.1, geo.region.h, limit),
        );
        if current != capacity {
            pipeline.slots[index] = pipeline.build_slot(device, geo.region, capacity);
        }
        let slot = &mut pipeline.slots[index];
        slot.region = geo.region;
        slot.scissor = geo.scissor;
        slot.active = true;

        // Larger radii widen the taps instead of adding passes.
        let offset = (self.radius / 20.0).clamp(0.5, 2.5);
        let region_w = geo.region.w as f32;
        let region_h = geo.region.h as f32;
        for src in 0..SCRATCH_TEXTURES {
            let (tw, th) = texture_size(slot.capacity, src);
            let (active_w, active_h) = texture_size((geo.region.w, geo.region.h), src);
            let last = src + 1 == SCRATCH_TEXTURES;
            let (mask, corner, strength) = if last {
                (geo.mask, self.corner * scale, self.strength)
            } else {
                ([0.0; 4], 0.0, 0.0)
            };
            write_uniforms(
                queue,
                &slot.passes[src].uniforms,
                [
                    1.0 / tw as f32,
                    1.0 / th as f32,
                    offset,
                    0.0,
                    mask[0],
                    mask[1],
                    mask[2],
                    mask[3],
                    corner,
                    region_w,
                    region_h,
                    strength,
                    active_w as f32,
                    active_h as f32,
                    0.0,
                    0.0,
                ],
            );
        }
    }

    fn render_with_frame(
        &self,
        pipeline: &BlurPipeline,
        encoder: &mut wgpu::CommandEncoder,
        frame: Option<&wgpu::Texture>,
        target: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
    ) {
        let Some(frame) = frame else {
            return;
        };
        let index = self.slot.load(Ordering::Acquire);
        let Some(slot) = pipeline.slots.get(index).filter(|slot| slot.active) else {
            return;
        };
        if frame.format() != pipeline.format {
            return;
        }
        let left = slot.scissor.x.max(clip_bounds.x);
        let top = slot.scissor.y.max(clip_bounds.y);
        let right = (slot.scissor.x + slot.scissor.w).min(clip_bounds.x + clip_bounds.width);
        let bottom = (slot.scissor.y + slot.scissor.h).min(clip_bounds.y + clip_bounds.height);
        if right <= left || bottom <= top {
            return;
        }
        let region = slot.region;
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: frame,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: region.x,
                    y: region.y,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            slot.textures[0].as_image_copy(),
            extent(region.w, region.h),
        );
        // Pass i renders into texture `targets[i]` (the last composites into the frame).
        for dst in 1..SCRATCH_TEXTURES {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("wallora.backdrop_blur.pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &slot.views[dst],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            rpass.set_pipeline(if dst <= LEVELS {
                &pipeline.down
            } else {
                &pipeline.up
            });
            let (width, height) = texture_size((region.w, region.h), dst);
            rpass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
            rpass.set_bind_group(0, &slot.passes[dst - 1].bind_group, &[]);
            rpass.draw(0..3, 0..1);
        }
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("wallora.backdrop_blur.composite"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        rpass.set_pipeline(&pipeline.composite);
        rpass.set_bind_group(0, &slot.passes[SCRATCH_TEXTURES - 1].bind_group, &[]);
        rpass.set_viewport(
            region.x as f32,
            region.y as f32,
            region.w as f32,
            region.h as f32,
            0.0,
            1.0,
        );
        rpass.set_scissor_rect(left, top, right - left, bottom - top);
        rpass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::advanced::renderer::{Headless, Renderer as _};
    use iced::{Color, Pixels, Size};
    use iced_wgpu::primitive::Renderer as _;

    fn gpu_renderer() -> Option<iced::Renderer> {
        let renderer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(<iced::Renderer as Headless>::new(
                iced::Font::default(),
                Pixels(16.0),
                Some("wgpu"),
            ));
        if renderer.is_none() {
            eprintln!("no wgpu adapter; skipping the GPU blur check");
        }
        renderer
    }

    #[test]
    fn region_pads_the_overlay_and_clamps_to_the_frame() {
        let bounds = Rectangle {
            x: 100.0,
            y: 50.0,
            width: 200.0,
            height: 120.0,
        };
        let geo = geometry(bounds, 1.5, (1000, 800), 36.0).unwrap();
        assert_eq!(
            geo.scissor,
            RectU32 {
                x: 150,
                y: 75,
                w: 300,
                h: 180
            }
        );
        assert_eq!(
            geo.region,
            RectU32 {
                x: 114,
                y: 39,
                w: 372,
                h: 252
            }
        );
        assert_eq!(geo.mask, [36.0, 36.0, 300.0, 180.0]);

        // An overlay hanging off the frame edge never indexes outside the texture.
        let edge = Rectangle {
            x: -40.0,
            y: 700.0,
            width: 300.0,
            height: 300.0,
        };
        let geo = geometry(edge, 1.0, (1000, 800), 36.0).unwrap();
        assert!(geo.region.x + geo.region.w <= 1000 && geo.region.y + geo.region.h <= 800);
        assert!(geo.scissor.x + geo.scissor.w <= 1000 && geo.scissor.y + geo.scissor.h <= 800);
        let off = Rectangle {
            x: 2000.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        };
        assert!(geometry(off, 1.0, (1000, 800), 36.0).is_none());
    }

    #[test]
    fn scratch_capacity_rounds_up_reuses_and_shrinks_after_a_large_drop() {
        let limit = 1600;
        assert_eq!(scratch_capacity(0, 729, limit), 768);
        assert_eq!(scratch_capacity(768, 730, limit), 768);
        assert_eq!(scratch_capacity(768, 385, limit), 768);
        assert_eq!(scratch_capacity(768, 381, limit), 384);
        assert_eq!(scratch_capacity(768, 769, limit), 832);
        assert_eq!(scratch_capacity(0, 1580, 1587), 1587);
    }

    /// Draws a hard black/white edge, blurs a rounded window over it on the real GPU renderer
    /// and reads the pixels back. Skipped on machines without a usable adapter.
    #[test]
    fn gpu_blur_softens_only_inside_the_overlay() {
        use iced::advanced::renderer::Quad;
        use iced::{Background, Border};

        let Some(mut renderer) = gpu_renderer() else {
            return;
        };
        let size = Size::new(160.0, 80.0);
        let view = Rectangle::with_size(size);
        renderer.reset(view);
        // Left half black, right half white: one hard vertical edge at x = 80.
        renderer.with_layer(view, |r| {
            r.fill_quad(
                Quad {
                    bounds: Rectangle::new(iced::Point::new(80.0, 0.0), Size::new(80.0, 80.0)),
                    border: Border::default(),
                    ..Quad::default()
                },
                Background::Color(Color::WHITE),
            );
        });
        let overlay = Rectangle::new(iced::Point::new(40.0, 10.0), Size::new(80.0, 60.0));
        let clip = Rectangle {
            y: 10.0,
            height: 50.0,
            ..view
        };
        renderer.with_layer(clip, |r| {
            r.draw_primitive(overlay, BlurPrimitive::new(20.0, 12.0, 1.0));
        });
        let pixels = renderer.screenshot(Size::new(160, 80), 1.0, Color::BLACK);
        let red = |x: usize, y: usize| pixels[(y * 160 + x) * 4] as i32;
        // Outside the overlay the edge is still hard.
        assert_eq!((red(78, 40 + 35), red(82, 40 + 35)), (0, 255));
        assert_eq!((red(20, 5), red(150, 5)), (0, 255));
        // Inside the overlay's mask but outside its layer clip, the edge is also unchanged.
        assert_eq!((red(78, 65), red(82, 65)), (0, 255));
        // Inside it the same edge is now a gradient.
        assert!(
            red(74, 40) > 10,
            "left of the edge picked up light: {}",
            red(74, 40)
        );
        assert!(
            red(86, 40) < 245,
            "right of the edge picked up dark: {}",
            red(86, 40)
        );
        assert!(red(74, 40) < red(80, 40) && red(80, 40) < red(86, 40));
        // The rounded corner is masked: the very corner pixel is untouched.
        assert_eq!(red(40, 10), 0);
    }

    #[test]
    fn gpu_blur_preserves_translucent_alpha_under_the_mask() {
        let Some(mut renderer) = gpu_renderer() else {
            return;
        };
        let view = Rectangle::with_size(Size::new(96.0, 80.0));
        // Both regions use a 128 px wide allocation. The smaller frame must not sample the
        // stale tail of the first capture, even though it has a different clear colour.
        for (width, clear_alpha, expected) in [(78.0, 0.80, 204), (59.0, 0.40, 102)] {
            let overlay = Rectangle::new(iced::Point::new(12.0, 16.0), Size::new(width, 48.0));
            renderer.reset(view);
            renderer.with_layer(view, |r| {
                r.draw_primitive(overlay, BlurPrimitive::new(4.0, 8.0, 1.0));
            });
            let pixels = renderer.screenshot(
                Size::new(96, 80),
                1.0,
                Color::BLACK.scale_alpha(clear_alpha),
            );
            let alpha = |x: usize, y: usize| pixels[(y * 96 + x) * 4 + 3];
            assert_eq!(alpha(10, 10), expected);
            assert_eq!(alpha(48, 40), expected);
            assert_eq!(alpha(12 + width as usize - 2, 40), expected);
        }
    }
}
