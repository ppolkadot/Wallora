use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use iced::gradient::Linear;
use iced::wgpu;
use iced::widget::shader::{self, Shader, Viewport};
use iced::widget::{Space, container};
use iced::{Background, Border, Color, Element, Length, Radians, Rectangle, mouse};

use crate::theme::palette;

static NEXT_AURORA_ID: AtomicU64 = AtomicU64::new(1);

const AURORA_WGSL: &str = r#"
struct AuroraUniforms {
    colors: array<vec4<f32>, 5>,
    rect_params: vec4<f32>, // width, height, radius, intensity
    anim_params: vec4<f32>, // phase, grain_strength, unused, unused
};

@group(0) @binding(0)
var<uniform> u: AuroraUniforms;

// iced builds with `web-colors` blend in sRGB space on a non-sRGB surface, so the shader must
// write encoded values itself. On an sRGB surface the hardware encodes instead.
const OUTPUT_ENCODE: bool = {OUTPUT_ENCODE};

fn srgb_encode(c: vec3<f32>) -> vec3<f32> {
    let lo = c * 12.92;
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VertexOut {
    var pos: vec2<f32>;
    if (idx == 0u) {
        pos = vec2<f32>(-1.0, -1.0);
    } else if (idx == 1u) {
        pos = vec2<f32>(3.0, -1.0);
    } else {
        pos = vec2<f32>(-1.0, 3.0);
    }
    var out: VertexOut;
    out.position = vec4<f32>(pos, 0.0, 1.0);
    out.uv = vec2<f32>(pos.x * 0.5 + 0.5, 0.5 - pos.y * 0.5);
    return out;
}

fn rounded_rect_sdf(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let q = abs(p) - (half_size - vec2<f32>(radius));
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}

fn interleaved_gradient_noise(frag_xy: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(frag_xy, vec2<f32>(0.06711056, 0.00583715))));
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let size = max(u.rect_params.xy, vec2<f32>(1.0, 1.0));
    let radius = min(u.rect_params.z, min(size.x, size.y) * 0.5);
    let intensity = clamp(u.rect_params.w, 0.0, 1.0);
    let phase = u.anim_params.x;
    let grain_amp = u.anim_params.y;

    let px = in.uv * size;
    let sdf = rounded_rect_sdf(px - size * 0.5, size * 0.5, radius);
    let aa = clamp(0.5 - sdf, 0.0, 1.0);
    if (aa <= 0.001) {
        discard;
    }

    let drift = vec2<f32>(cos(phase * 0.7) * 0.06, sin(phase * 0.55) * 0.06);
    let anchors = array<vec2<f32>, 5>(
        vec2<f32>(0.16, 0.22) + drift,
        vec2<f32>(0.84, 0.20) - drift * 0.8,
        vec2<f32>(0.78, 0.82) + vec2<f32>(-drift.y, drift.x),
        vec2<f32>(0.20, 0.80) + drift * 0.5,
        vec2<f32>(0.50, 0.50)
    );

    var accum = vec3<f32>(0.0);
    var total_w = 0.0001;
    for (var i = 0; i < 5; i = i + 1) {
        let d = distance(in.uv, anchors[i]);
        let w = exp(-d * d * 4.2);
        accum = accum + u.colors[i].rgb * w;
        total_w = total_w + w;
    }
    var rgb = accum / total_w;

    // Subtle top-edge specular refraction rim typical of Apple Liquid Glass surfaces.
    let rim = smoothstep(2.2, 0.0, px.y) * 0.075 * intensity;
    rgb = rgb + vec3<f32>(rim);

    let grain = (interleaved_gradient_noise(in.position.xy) - 0.5) * grain_amp;
    rgb = max(rgb + vec3<f32>(grain), vec3<f32>(0.0));
    if (OUTPUT_ENCODE) {
        rgb = srgb_encode(rgb);
    }

    let alpha = aa * intensity;
    return vec4<f32>(rgb * alpha, alpha);
}
"#;

/// Aurora shader source for a surface format: `encode_output` is set when the swapchain is not
/// sRGB, so the shader applies the transfer function the hardware would otherwise apply.
pub fn aurora_wgsl_source(encode_output: bool) -> String {
    AURORA_WGSL.replace(
        "{OUTPUT_ENCODE}",
        if encode_output { "true" } else { "false" },
    )
}

pub fn parse_hex_color(raw: &str) -> Option<Color> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(Color::from_rgb8(r, g, b))
}

fn attenuate_for_surface(color: Color, max_channel: f32) -> Color {
    let peak = color.r.max(color.g).max(color.b);
    let scale = if peak > max_channel && peak > f32::EPSILON {
        max_channel / peak
    } else {
        1.0
    };
    Color {
        r: (color.r * scale).max(0.06),
        g: (color.g * scale).max(0.06),
        b: (color.b * scale).max(0.08),
        a: 1.0,
    }
}

/// Converts Wallhaven hex palette strings into 5 attenuated colors suitable for dark glass meshes.
pub fn palette_colors_from_hex(hexes: &[String]) -> [Color; 5] {
    let fallback = [
        Color::from_rgb8(0x28, 0x24, 0x36),
        Color::from_rgb8(0x36, 0x27, 0x22),
        Color::from_rgb8(0x1D, 0x23, 0x32),
        Color::from_rgb8(0x24, 0x1F, 0x2B),
        palette::SURFACE_RAISED,
    ];
    let parsed: Vec<Color> = hexes
        .iter()
        .filter_map(|h| parse_hex_color(h))
        .map(|c| attenuate_for_surface(c, 0.55))
        .collect();
    if parsed.is_empty() {
        return fallback;
    }
    [
        parsed[0],
        *parsed.get(1).unwrap_or(&parsed[0]),
        *parsed.get(2).unwrap_or(&fallback[2]),
        *parsed.get(3).unwrap_or(&fallback[3]),
        *parsed.get(4).unwrap_or(&parsed[0]),
    ]
}

pub fn pack_uniforms(
    colors: &[Color; 5],
    width: f32,
    height: f32,
    radius: f32,
    intensity: f32,
    phase: f32,
    grain: f32,
) -> [u8; 112] {
    let mut out = [0u8; 112];
    let mut offset = 0usize;
    let mut push_f32 = |val: f32| {
        out[offset..offset + 4].copy_from_slice(&val.to_ne_bytes());
        offset += 4;
    };
    for color in colors {
        let lin = color.into_linear();
        push_f32(lin[0]);
        push_f32(lin[1]);
        push_f32(lin[2]);
        push_f32(lin[3]);
    }
    push_f32(width.max(1.0));
    push_f32(height.max(1.0));
    push_f32(radius.max(0.0));
    push_f32(intensity.clamp(0.0, 1.0));
    push_f32(phase);
    push_f32(grain.max(0.0));
    push_f32(0.0);
    push_f32(0.0);
    out
}

#[derive(Debug, Clone)]
pub struct AuroraProgram {
    colors: [Color; 5],
    radius: f32,
    intensity: f32,
    phase: f32,
}

#[derive(Debug)]
pub struct AuroraState {
    id: u64,
}

impl Default for AuroraState {
    fn default() -> Self {
        Self {
            id: NEXT_AURORA_ID.fetch_add(1, Ordering::Relaxed),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AuroraPrimitive {
    id: u64,
    colors: [Color; 5],
    radius: f32,
    intensity: f32,
    phase: f32,
}

struct AuroraGpuEntry {
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    last_bytes: [u8; 112],
    last_frame: u64,
}

pub struct AuroraPipeline {
    render_pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    entries: HashMap<u64, AuroraGpuEntry>,
    frame_counter: u64,
}

impl shader::Pipeline for AuroraPipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("wallora.aurora.shader"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Owned(aurora_wgsl_source(
                !format.is_srgb(),
            ))),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wallora.aurora.bind_group_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(112),
                },
                count: None,
            }],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("wallora.aurora.pipeline_layout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let render_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("wallora.aurora.render_pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: 1,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview: None,
            cache: None,
        });

        Self {
            render_pipeline,
            bind_group_layout,
            entries: HashMap::new(),
            frame_counter: 0,
        }
    }

    fn trim(&mut self) {
        self.frame_counter = self.frame_counter.saturating_add(1);
        let now = self.frame_counter;
        self.entries
            .retain(|_, entry| now.saturating_sub(entry.last_frame) <= 180);
    }
}

impl shader::Primitive for AuroraPrimitive {
    type Pipeline = AuroraPipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        let scale = viewport.scale_factor();
        let bytes = pack_uniforms(
            &self.colors,
            bounds.width * scale,
            bounds.height * scale,
            self.radius * scale,
            self.intensity,
            self.phase,
            1.5 / 255.0,
        );
        let frame = pipeline.frame_counter;

        let entry = pipeline.entries.entry(self.id).or_insert_with(|| {
            let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("wallora.aurora.uniforms"),
                size: 128,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("wallora.aurora.bind_group"),
                layout: &pipeline.bind_group_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.as_entire_binding(),
                }],
            });
            queue.write_buffer(&uniform_buffer, 0, &bytes);
            AuroraGpuEntry {
                uniform_buffer,
                bind_group,
                last_bytes: bytes,
                last_frame: frame,
            }
        });

        if entry.last_bytes != bytes {
            queue.write_buffer(&entry.uniform_buffer, 0, &bytes);
            entry.last_bytes = bytes;
        }
        entry.last_frame = frame;
    }

    fn draw(&self, pipeline: &Self::Pipeline, render_pass: &mut wgpu::RenderPass<'_>) -> bool {
        let Some(entry) = pipeline.entries.get(&self.id) else {
            return true;
        };
        render_pass.set_pipeline(&pipeline.render_pipeline);
        render_pass.set_bind_group(0, &entry.bind_group, &[]);
        render_pass.draw(0..3, 0..1);
        true
    }
}

impl<Message> shader::Program<Message> for AuroraProgram {
    type State = AuroraState;
    type Primitive = AuroraPrimitive;

    fn draw(
        &self,
        state: &Self::State,
        _cursor: mouse::Cursor,
        _bounds: Rectangle,
    ) -> Self::Primitive {
        AuroraPrimitive {
            id: state.id,
            colors: self.colors,
            radius: self.radius,
            intensity: self.intensity,
            phase: self.phase,
        }
    }
}

/// Renders a GPU `LiquidAurora` color-mesh surface backed by a deterministic `Linear` gradient
/// container so headless `tiny-skia` tests and solid high-contrast modes render cleanly too.
pub fn aurora_box<'a, Message: 'a>(
    colors: [Color; 5],
    radius: f32,
    intensity: f32,
    phase: f32,
    solid_fallback: bool,
) -> Element<'a, Message> {
    let alpha = intensity.clamp(0.0, 1.0);
    let stop_a = Color {
        a: alpha,
        ..colors[0]
    };
    let stop_b = Color {
        a: alpha,
        ..colors[1]
    };

    let content: Element<'a, Message> = if solid_fallback {
        Space::new().width(Length::Fill).height(Length::Fill).into()
    } else {
        Shader::new(AuroraProgram {
            colors,
            radius,
            intensity: alpha,
            phase,
        })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    };

    container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Gradient(
                Linear::new(Radians(0.85))
                    .add_stop(0.0, stop_a)
                    .add_stop(1.0, stop_b)
                    .into(),
            )),
            border: Border {
                radius: radius.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_colors_fallback_and_attenuate_bright_hex_swatches() {
        let fallback = palette_colors_from_hex(&[]);
        assert_eq!(fallback.len(), 5);

        let bright = palette_colors_from_hex(&["#ffffff".to_string(), "#ff7a1a".to_string()]);
        assert!(bright[0].r <= 0.56 && bright[0].g <= 0.56 && bright[0].b <= 0.56);
        assert!(bright[1].r > bright[1].b);
    }

    #[test]
    fn aurora_wgsl_validates_for_both_output_modes() {
        for encode in [true, false] {
            let source = aurora_wgsl_source(encode);
            assert!(
                !source.contains("{OUTPUT_ENCODE}"),
                "placeholder left behind"
            );
            let module = wgpu::naga::front::wgsl::parse_str(&source)
                .unwrap_or_else(|e| panic!("wgsl does not parse: {}", e.emit_to_string(&source)));
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .expect("wgsl validates");
        }
    }

    #[test]
    fn pack_uniforms_produces_exact_112_byte_wgsl_layout() {
        let colors = [palette::ACCENT; 5];
        let packed = pack_uniforms(&colors, 320.0, 200.0, 12.0, 0.9, 1.25, 0.005);
        assert_eq!(packed.len(), 112);

        let width = f32::from_ne_bytes(packed[80..84].try_into().unwrap());
        let height = f32::from_ne_bytes(packed[84..88].try_into().unwrap());
        let radius = f32::from_ne_bytes(packed[88..92].try_into().unwrap());
        let intensity = f32::from_ne_bytes(packed[92..96].try_into().unwrap());
        let phase = f32::from_ne_bytes(packed[96..100].try_into().unwrap());

        assert_eq!(width, 320.0);
        assert_eq!(height, 200.0);
        assert_eq!(radius, 12.0);
        assert_eq!(intensity, 0.9);
        assert_eq!(phase, 1.25);
    }
}
