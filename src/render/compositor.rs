//! Offscreen compositor. Each canvas (Landscape, Portrait) is an RGBA8
//! texture that egui shows as the preview and that is read back for encoding.
//! In Studio mode each canvas also has a "staged" texture for the preview of
//! the scene that is about to go live.
//!
//! Frame flow today (CPU copy path):
//!   appsink (RGBA, system memory) -> queue.write_texture -> effect passes ->
//!   draw quads -> copy_texture_to_buffer -> map_async -> appsrc (RGBA) ->
//!   videoconvert -> encoder
//!
//! Per frame the compositor turns the frame plans into a flat list of GPU
//! steps (`Step`): effect passes on pooled textures, render passes on a
//! canvas / staged / temp target, and backdrop copies that blend modes need
//! (a blend-mode layer reads a copy of everything drawn under it, then writes
//! the finished pixel). Then it encodes them in order into one command buffer.
//!
//! TODO(zero-copy): replace both copies with DMA-BUF:
//!   * input: negotiate `video/x-raw(memory:DMABuf)` on pipewiresrc and import
//!     the dmabuf fd as a Vulkan image (wgpu-hal `texture_from_raw` with
//!     VK_EXT_external_memory_dma_buf + image_drm_format_modifier).
//!   * output: export the canvas VkImage as a dmabuf (or CUDA-interop on
//!     NVIDIA) and feed `cudaupload`/`nvh264enc` without touching system RAM,
//!     plus an RGBA->NV12 conversion pass on the GPU.
//!
//! Keep this module's public surface (`upload`, `render`, `poll_readback`)
//! stable so that path can slot in behind it.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use eframe::egui_wgpu::wgpu;

use crate::capture::frames::VideoFrame;
use crate::model::effects::{parse_cube, BlendMode, EffectKind};
use crate::model::layout::{place, Crop, FitMode, Rect, Transform};
use crate::model::transition::{DrawItem, FramePlan, MatteLayout, STINGER_SOURCE};
use crate::model::{Canvas, SourceId};

pub const CANVAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Effect passes run at the source's resolution, capped to this long side.
const MAX_EFFECT_SIDE: u32 = 3840;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct QuadUniform {
    dst: [f32; 4],
    uv: [f32; 4],
    color: [f32; 4],
    radii: [f32; 4],
    canvas: [f32; 2],
    rot: [f32; 2],
    flip: [f32; 2],
    opacity: f32,
    mode: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, Default)]
struct FxUniform {
    p0: [f32; 4],
    p1: [f32; 4],
    p2: [f32; 4],
    texel: [f32; 2],
    dir: [f32; 2],
    kind: f32,
    pad: [f32; 3],
}

struct Tex {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// Sampled binding (texture + sampler).
    bind: wgpu::BindGroup,
    /// Texel-load binding (used as a backdrop / matte input).
    load_bind: Option<wgpu::BindGroup>,
    w: u32,
    h: u32,
}

struct SourceTex {
    tex: Tex,
    seq: u64,
}

/// Which texture a draw samples.
#[derive(Clone, Copy, Debug)]
enum TexRef {
    Source(SourceId),
    Pool(usize),
    TempA(usize),
    TempB(usize),
}

/// Where a render pass draws.
#[derive(Clone, Copy, Debug)]
enum TargetRef {
    Canvas(usize),
    Staged(usize),
    TempA(usize),
    TempB(usize),
}

/// One output slot: a canvas, or its staged (Studio mode preview) twin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub canvas: Canvas,
    pub staged: bool,
}

impl Slot {
    pub fn program(canvas: Canvas) -> Self {
        Self { canvas, staged: false }
    }
    pub fn staged(canvas: Canvas) -> Self {
        Self { canvas, staged: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pipe {
    Over,
    Shadow,
    Blend,
    Matte,
}

struct Draw {
    pipe: Pipe,
    uniform: u32,
    tex: Option<TexRef>,
    /// Texel-load input (backdrop copy for Blend, scene B for Matte).
    load: Option<LoadRef>,
}

#[derive(Clone, Copy, Debug)]
enum LoadRef {
    Backdrop(usize),
    TempB(usize),
}

enum Step {
    Effect { input: TexRef, output: usize, uniform: u32, lut: Option<String> },
    Pass { target: TargetRef, clear: Option<wgpu::Color>, draws: Vec<Draw> },
    CopyBackdrop { target: TargetRef, canvas: usize },
}

const IDLE: u8 = 0;
const QUEUED: u8 = 1;
const MAPPED: u8 = 2;
const FAILED: u8 = 3;

struct Staging {
    buf: wgpu::Buffer,
    state: Arc<AtomicU8>,
    padded_row: u32,
    w: u32,
    h: u32,
}

/// A canvas frame read back from the GPU (tightly packed RGBA).
pub struct ReadFrame {
    pub canvas: Canvas,
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

struct CanvasTarget {
    tex: Tex,
    staged: Tex,
    temps: Option<(Tex, Tex)>,
    backdrop: Option<Tex>,
    staging: Vec<Staging>,
    /// Indices into `staging` in submission order.
    inflight: VecDeque<usize>,
}

struct PoolTex {
    tex: Tex,
    busy: bool,
    idle_frames: u32,
}

struct LutTex {
    bind: wgpu::BindGroup,
    size: usize,
    dmin: [f32; 3],
    dmax: [f32; 3],
}

/// A dynamic-offset uniform buffer holding one struct per draw.
struct UniformRing {
    buf: wgpu::Buffer,
    bind: wgpu::BindGroup,
    cap: u64,
    stride: u64,
    item: u64,
}

impl UniformRing {
    fn new(device: &wgpu::Device, bgl: &wgpu::BindGroupLayout, item: u64, cap: u64) -> Self {
        let align = device.limits().min_uniform_buffer_offset_alignment as u64;
        let stride = item.div_ceil(align) * align;
        let (buf, bind) = Self::alloc(device, bgl, stride, cap, item);
        Self { buf, bind, cap, stride, item }
    }
    fn alloc(device: &wgpu::Device, bgl: &wgpu::BindGroupLayout, stride: u64, cap: u64, item: u64) -> (wgpu::Buffer, wgpu::BindGroup) {
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("weavr-uniforms"),
            size: stride * cap,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("weavr-uniforms"),
            layout: bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &buf, offset: 0, size: wgpu::BufferSize::new(item) }),
            }],
        });
        (buf, bind)
    }
    fn upload<T: Pod>(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bgl: &wgpu::BindGroupLayout, items: &[T]) {
        let needed = items.len().max(1) as u64;
        if needed > self.cap {
            self.cap = needed.next_power_of_two();
            let (b, g) = Self::alloc(device, bgl, self.stride, self.cap, self.item);
            self.buf = b;
            self.bind = g;
        }
        if items.is_empty() {
            return;
        }
        let mut bytes = vec![0u8; (self.stride * items.len() as u64) as usize];
        for (i, u) in items.iter().enumerate() {
            let off = i * self.stride as usize;
            let b = bytemuck::bytes_of(u);
            bytes[off..off + b.len()].copy_from_slice(b);
        }
        queue.write_buffer(&self.buf, 0, &bytes);
    }
    fn offset(&self, i: u32) -> u32 {
        (i as u64 * self.stride) as u32
    }
}

struct Pipelines {
    over: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    blend: wgpu::RenderPipeline,
    matte: wgpu::RenderPipeline,
    effect: wgpu::RenderPipeline,
}

pub struct Compositor {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipes: Pipelines,
    tex_bgl: wgpu::BindGroupLayout,
    load_bgl: wgpu::BindGroupLayout,
    quad_bgl: wgpu::BindGroupLayout,
    fx_bgl: wgpu::BindGroupLayout,
    lut_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    quads: UniformRing,
    fxs: UniformRing,
    sources: HashMap<SourceId, SourceTex>,
    canvases: [CanvasTarget; 2],
    pool: Vec<PoolTex>,
    luts: HashMap<String, Option<LutTex>>,
    dummy_lut: wgpu::BindGroup,
    /// Frames we could not read back because all staging buffers were busy.
    pub dropped_readbacks: u64,
}

const STAGING_SLOTS: usize = 3;

fn premul_blend() -> wgpu::BlendState {
    let c = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    };
    wgpu::BlendState { color: c, alpha: c }
}

impl Compositor {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, sizes: [(u32, u32); 2]) -> Self {
        let quad_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("weavr-quad"),
            source: wgpu::ShaderSource::Wgsl(include_str!("quad.wgsl").into()),
        });
        let fx_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("weavr-effects"),
            source: wgpu::ShaderSource::Wgsl(include_str!("effects.wgsl").into()),
        });
        let uniform_bgl = |label: &str, size: usize| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(size as u64),
                    },
                    count: None,
                }],
            })
        };
        let quad_bgl = uniform_bgl("quad-uniform", std::mem::size_of::<QuadUniform>());
        let fx_bgl = uniform_bgl("fx-uniform", std::mem::size_of::<FxUniform>());
        let sampled_bgl = |label: &str, dim: wgpu::TextureViewDimension| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: dim,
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
                ],
            })
        };
        let tex_bgl = sampled_bgl("quad-texture", wgpu::TextureViewDimension::D2);
        let lut_bgl = sampled_bgl("lut-texture", wgpu::TextureViewDimension::D3);
        let load_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("load-texture"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });

        let layout = |label: &str, groups: &[&wgpu::BindGroupLayout]| {
            let g: Vec<Option<&wgpu::BindGroupLayout>> = groups.iter().map(|b| Some(*b)).collect();
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(label), bind_group_layouts: &g, immediate_size: 0 })
        };
        let quad_layout = layout("quad-layout", &[&quad_bgl, &tex_bgl]);
        let shadow_layout = layout("shadow-layout", &[&quad_bgl]);
        let load_layout = layout("blend-layout", &[&quad_bgl, &tex_bgl, &load_bgl]);
        let fx_layout = layout("fx-layout", &[&fx_bgl, &tex_bgl, &lut_bgl]);

        let mk_pipe = |label: &str, layout: &wgpu::PipelineLayout, module: &wgpu::ShaderModule, vs: &str, fs: &str, blend: Option<wgpu::BlendState>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState { module, entry_point: Some(vs), compilation_options: Default::default(), buffers: &[] },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format: CANVAS_FORMAT, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipes = Pipelines {
            over: mk_pipe("quad-over", &quad_layout, &quad_shader, "vs_main", "fs_main", Some(premul_blend())),
            shadow: mk_pipe("quad-shadow", &shadow_layout, &quad_shader, "vs_main", "fs_shadow", Some(premul_blend())),
            blend: mk_pipe("quad-blend", &load_layout, &quad_shader, "vs_main", "fs_blend", None),
            matte: mk_pipe("quad-matte", &load_layout, &quad_shader, "vs_main", "fs_matte", Some(premul_blend())),
            effect: mk_pipe("effect", &fx_layout, &fx_shader, "vs_full", "fs_effect", None),
        };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("quad-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let quads = UniformRing::new(&device, &quad_bgl, std::mem::size_of::<QuadUniform>() as u64, 64);
        let fxs = UniformRing::new(&device, &fx_bgl, std::mem::size_of::<FxUniform>() as u64, 16);
        let dummy_lut = Self::make_lut_bind(&device, &queue, &lut_bgl, &sampler, 2, &crate::model::effects::Lut3d::identity(2).to_rgba16f());
        let mk = |i: usize| {
            let (w, h) = sizes[i];
            CanvasTarget {
                tex: Self::make_tex(&device, &tex_bgl, &load_bgl, &sampler, w, h, true, "canvas"),
                staged: Self::make_tex(&device, &tex_bgl, &load_bgl, &sampler, w, h, true, "staged"),
                temps: None,
                backdrop: None,
                staging: Vec::new(),
                inflight: VecDeque::new(),
            }
        };
        let canvases = [mk(0), mk(1)];
        Self {
            device,
            queue,
            pipes,
            tex_bgl,
            load_bgl,
            quad_bgl,
            fx_bgl,
            lut_bgl,
            sampler,
            quads,
            fxs,
            sources: HashMap::new(),
            canvases,
            pool: Vec::new(),
            luts: HashMap::new(),
            dummy_lut,
            dropped_readbacks: 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_tex(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        load_bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        w: u32,
        h: u32,
        render_target: bool,
        label: &str,
    ) -> Tex {
        let mut usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        if render_target {
            usage |= wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: CANVAS_FORMAT,
            usage,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            ],
        });
        let load_bind = render_target.then(|| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(label),
                layout: load_bgl,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }],
            })
        });
        Tex { texture, view, bind, load_bind, w: w.max(1), h: h.max(1) }
    }

    fn new_tex(&self, w: u32, h: u32, render_target: bool, label: &str) -> Tex {
        Self::make_tex(&self.device, &self.tex_bgl, &self.load_bgl, &self.sampler, w, h, render_target, label)
    }

    fn make_lut_bind(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        size: usize,
        texels: &[u16],
    ) -> wgpu::BindGroup {
        let s = size as u32;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lut"),
            size: wgpu::Extent3d { width: s, height: s, depth_or_array_layers: s },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            bytemuck::cast_slice(texels),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(s * 8), rows_per_image: Some(s) },
            wgpu::Extent3d { width: s, height: s, depth_or_array_layers: s },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lut"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            ],
        })
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn canvas_size(&self, c: Canvas) -> (u32, u32) {
        let t = &self.canvases[c.index()].tex;
        (t.w, t.h)
    }

    /// The preview/output texture of a canvas (register it with egui).
    pub fn canvas_view(&self, c: Canvas) -> &wgpu::TextureView {
        &self.canvases[c.index()].tex.view
    }

    /// The Studio-mode preview (staged scene) texture of a canvas.
    pub fn staged_view(&self, c: Canvas) -> &wgpu::TextureView {
        &self.canvases[c.index()].staged.view
    }

    /// Recreate a canvas at a new size. Returns true when it changed (the
    /// caller must re-register the egui textures, program and staged).
    pub fn ensure_canvas_size(&mut self, c: Canvas, w: u32, h: u32) -> bool {
        let ci = c.index();
        if self.canvases[ci].tex.w == w && self.canvases[ci].tex.h == h {
            return false;
        }
        let tex = self.new_tex(w, h, true, "canvas");
        let staged = self.new_tex(w, h, true, "staged");
        let ct = &mut self.canvases[ci];
        ct.tex = tex;
        ct.staged = staged;
        ct.temps = None;
        ct.backdrop = None;
        ct.staging.clear();
        ct.inflight.clear();
        true
    }

    /// Upload a source frame if it is newer than what the GPU has.
    pub fn upload(&mut self, id: SourceId, seq: u64, f: &VideoFrame) {
        let needs_new = match self.sources.get(&id) {
            Some(s) if s.seq == seq => return,
            Some(s) => s.tex.w != f.width || s.tex.h != f.height,
            None => true,
        };
        if needs_new {
            let tex = self.new_tex(f.width, f.height, false, "source");
            self.sources.insert(id, SourceTex { tex, seq });
        }
        let st = self.sources.get_mut(&id).unwrap();
        st.seq = seq;
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &st.tex.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &f.data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(f.width * 4), rows_per_image: Some(f.height) },
            wgpu::Extent3d { width: f.width, height: f.height, depth_or_array_layers: 1 },
        );
    }

    pub fn last_seq(&self, id: SourceId) -> u64 {
        self.sources.get(&id).map(|s| s.seq).unwrap_or(0)
    }

    /// Forget a source's texture (e.g. the stinger after it finished).
    pub fn remove_source(&mut self, id: SourceId) {
        self.sources.remove(&id);
    }

    /// Drop GPU textures of sources that no longer exist.
    pub fn retain_sources(&mut self, keep: impl Fn(&SourceId) -> bool) {
        self.sources.retain(|k, _| *k == STINGER_SOURCE || keep(k));
    }

    /// Forget cached LUTs so edited .cube files are re-read.
    pub fn reload_luts(&mut self) {
        self.luts.clear();
    }

    // ---- planning ----------------------------------------------------------

    fn pool_acquire(&mut self, w: u32, h: u32) -> usize {
        if let Some(i) = self.pool.iter().position(|p| !p.busy && p.tex.w == w && p.tex.h == h) {
            self.pool[i].busy = true;
            self.pool[i].idle_frames = 0;
            return i;
        }
        let tex = self.new_tex(w, h, true, "effect");
        self.pool.push(PoolTex { tex, busy: true, idle_frames: 0 });
        self.pool.len() - 1
    }

    fn lut(&mut self, path: &str) -> Option<&LutTex> {
        if !self.luts.contains_key(path) {
            let loaded = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| parse_cube(&t));
            let entry = match loaded {
                Ok(lut) => {
                    let bind = Self::make_lut_bind(&self.device, &self.queue, &self.lut_bgl, &self.sampler, lut.size, &lut.to_rgba16f());
                    tracing::info!("loaded LUT {path} ({}³)", lut.size);
                    Some(LutTex { bind, size: lut.size, dmin: lut.domain_min, dmax: lut.domain_max })
                }
                Err(e) => {
                    tracing::warn!("LUT {path}: {e}");
                    None
                }
            };
            self.luts.insert(path.to_string(), entry);
        }
        self.luts.get(path).and_then(|e| e.as_ref())
    }

    /// Queue the item's effect passes; returns the texture to draw from.
    fn plan_effects(&mut self, item: &DrawItem, steps: &mut Vec<Step>, fx: &mut Vec<FxUniform>) -> Option<TexRef> {
        let st = self.sources.get(&item.source)?;
        let (sw, sh) = (st.tex.w, st.tex.h);
        let mut cur = TexRef::Source(item.source);
        if !item.effects.iter().any(|e| !e.is_shadow()) {
            return Some(cur);
        }
        let k = (MAX_EFFECT_SIDE as f32 / sw.max(sh) as f32).min(1.0);
        let (w, h) = (((sw as f32 * k).round() as u32).max(1), ((sh as f32 * k).round() as u32).max(1));
        let texel = [1.0 / w as f32, 1.0 / h as f32];
        for e in &item.effects {
            let mut passes: Vec<(FxUniform, Option<String>)> = Vec::new();
            match e {
                EffectKind::ChromaKey { key, similarity, smoothness, spill } => {
                    let c = key.to_f32();
                    passes.push((FxUniform { p0: [c[0], c[1], c[2], *similarity], p1: [*smoothness, *spill, 0.0, 0.0], kind: 1.0, ..Default::default() }, None));
                }
                EffectKind::ColorCorrection { brightness, contrast, saturation, hue, gamma, temperature } => {
                    passes.push((
                        FxUniform { p0: [*brightness, *contrast, *saturation, *hue], p1: [*gamma, *temperature, 0.0, 0.0], kind: 2.0, ..Default::default() },
                        None,
                    ));
                }
                EffectKind::Lut { path, intensity } => {
                    let path = path.trim().to_string();
                    if let Some(l) = self.lut(&path) {
                        passes.push((
                            FxUniform {
                                p0: [*intensity, 0.0, 0.0, 0.0],
                                p1: [l.dmin[0], l.dmin[1], l.dmin[2], l.size as f32],
                                p2: [l.dmax[0], l.dmax[1], l.dmax[2], 0.0],
                                kind: 3.0,
                                ..Default::default()
                            },
                            Some(path),
                        ));
                    }
                }
                EffectKind::Blur { radius } => {
                    let r = radius * k;
                    for dir in [[1.0, 0.0], [0.0, 1.0]] {
                        passes.push((FxUniform { p0: [r, 0.0, 0.0, 0.0], dir, kind: 4.0, ..Default::default() }, None));
                    }
                }
                EffectKind::Sharpen { amount } => {
                    passes.push((FxUniform { p0: [*amount, 0.0, 0.0, 0.0], kind: 5.0, ..Default::default() }, None));
                }
                EffectKind::DropShadow { .. } => {}
            }
            for (mut u, lut) in passes {
                u.texel = texel;
                let out = self.pool_acquire(w, h);
                steps.push(Step::Effect { input: cur, output: out, uniform: fx.len() as u32, lut });
                fx.push(u);
                cur = TexRef::Pool(out);
            }
        }
        Some(cur)
    }

    fn base_quad(dst: Rect, uv: Rect, cw: f32, ch: f32, rotation: f32) -> QuadUniform {
        let (s, c) = rotation.to_radians().sin_cos();
        QuadUniform {
            dst: [dst.x, dst.y, dst.w, dst.h],
            uv: [uv.x, uv.y, uv.w, uv.h],
            color: [1.0; 4],
            radii: [0.0; 4],
            canvas: [cw, ch],
            rot: [c, s],
            flip: [0.0, 0.0],
            opacity: 1.0,
            mode: 0.0,
        }
    }

    fn full_quad(cw: f32, ch: f32, opacity: f32) -> QuadUniform {
        QuadUniform { opacity, ..Self::base_quad(Rect::new(0.0, 0.0, cw, ch), Rect::new(0.0, 0.0, 1.0, 1.0), cw, ch, 0.0) }
    }

    /// Add one layer's draws (shadow, then the layer itself) to the steps
    /// that render into `target`.
    #[allow(clippy::too_many_arguments)]
    fn plan_item(
        &mut self,
        item: &DrawItem,
        target: TargetRef,
        ci: usize,
        cw: f32,
        ch: f32,
        steps: &mut Vec<Step>,
        quads: &mut Vec<QuadUniform>,
        fx: &mut Vec<FxUniform>,
        pass_draws: &mut Vec<Draw>,
    ) {
        if item.opacity <= 0.0 {
            return;
        }
        let Some((sw, sh)) = self.sources.get(&item.source).map(|s| (s.tex.w as f32, s.tex.h as f32)) else { return };
        let p = place(item.transform.rect, item.transform.fit, sw, sh, &item.crop);
        let rot = item.transform.rotation;
        let tr = Transform { rect: p.dst, fit: FitMode::Stretch, rotation: rot };
        let canvas_rect = Rect::new(0.0, 0.0, cw, ch);
        // Shadows first (they can reach the canvas even if the layer does not).
        for e in &item.effects {
            if let EffectKind::DropShadow { offset_x, offset_y, blur, color } = e {
                let b = blur.max(0.0);
                let d = Rect::new(p.dst.x - b + offset_x, p.dst.y - b + offset_y, p.dst.w + 2.0 * b, p.dst.h + 2.0 * b);
                let sb = Transform { rect: d, fit: FitMode::Stretch, rotation: rot }.bounds();
                if sb.intersect(&canvas_rect).is_none() {
                    continue;
                }
                let mut q = Self::base_quad(d, Rect::new(b, b, 0.0, 0.0), cw, ch, rot);
                q.color = color.to_f32();
                q.radii = item.radii;
                q.opacity = item.opacity;
                pass_draws.push(Draw { pipe: Pipe::Shadow, uniform: quads.len() as u32, tex: None, load: None });
                quads.push(q);
            }
        }
        if tr.bounds().intersect(&canvas_rect).is_none() {
            return;
        }
        // Effect passes are encoded before every render pass of the frame,
        // so they can simply be inserted at the front.
        let mut fx_steps = Vec::new();
        let Some(tex) = self.plan_effects(item, &mut fx_steps, fx) else { return };
        steps.splice(0..0, fx_steps);
        let mut q = Self::base_quad(p.dst, p.uv, cw, ch, rot);
        q.radii = item.radii;
        q.opacity = item.opacity;
        q.flip = [item.flip[0] as u8 as f32, item.flip[1] as u8 as f32];
        q.mode = item.blend.shader_id() as f32;
        let uniform = quads.len() as u32;
        quads.push(q);
        if item.blend == BlendMode::Normal {
            pass_draws.push(Draw { pipe: Pipe::Over, uniform, tex: Some(tex), load: None });
        } else {
            // Close the pass so far, copy it as the backdrop, and continue in
            // a new pass that starts with the blend draw.
            let draws = std::mem::take(pass_draws);
            steps.push(Step::Pass { target, clear: None, draws });
            steps.push(Step::CopyBackdrop { target, canvas: ci });
            pass_draws.push(Draw { pipe: Pipe::Blend, uniform, tex: Some(tex), load: Some(LoadRef::Backdrop(ci)) });
        }
    }

    /// Plan "draw these items into target" (cleared first).
    #[allow(clippy::too_many_arguments)]
    fn plan_items(
        &mut self,
        items: &[DrawItem],
        target: TargetRef,
        clear: wgpu::Color,
        ci: usize,
        steps: &mut Vec<Step>,
        quads: &mut Vec<QuadUniform>,
        fx: &mut Vec<FxUniform>,
    ) -> Vec<Draw> {
        let (cw, ch) = (self.canvases[ci].tex.w as f32, self.canvases[ci].tex.h as f32);
        // The first Pass for this target clears it; later ones load.
        steps.push(Step::Pass { target, clear: Some(clear), draws: Vec::new() });
        let mut draws = Vec::new();
        for it in items {
            self.plan_item(it, target, ci, cw, ch, steps, quads, fx, &mut draws);
        }
        draws
    }

    fn ensure_temps(&mut self, ci: usize) {
        if self.canvases[ci].temps.is_none() {
            let (w, h) = (self.canvases[ci].tex.w, self.canvases[ci].tex.h);
            let a = self.new_tex(w, h, true, "fade-a");
            let b = self.new_tex(w, h, true, "fade-b");
            self.canvases[ci].temps = Some((a, b));
        }
    }

    /// Quad that covers the canvas with (a region of) the stinger video,
    /// filling the canvas while keeping the video's aspect.
    fn stinger_quad(&self, region: [f32; 4], cw: f32, ch: f32) -> Option<QuadUniform> {
        let st = self.sources.get(&STINGER_SOURCE)?;
        let (vw, vh) = (st.tex.w as f32 * region[2], st.tex.h as f32 * region[3]);
        let p = place(Rect::new(0.0, 0.0, cw, ch), FitMode::Fill, vw, vh, &Crop::default());
        let uv = Rect::new(region[0] + p.uv.x * region[2], region[1] + p.uv.y * region[3], p.uv.w * region[2], p.uv.h * region[3]);
        Some(Self::base_quad(p.dst, uv, cw, ch, 0.0))
    }

    fn plan_slot(&mut self, slot: Slot, plan: &FramePlan, steps: &mut Vec<Step>, quads: &mut Vec<QuadUniform>, fx: &mut Vec<FxUniform>) {
        let ci = slot.canvas.index();
        let target = if slot.staged { TargetRef::Staged(ci) } else { TargetRef::Canvas(ci) };
        let (cw, ch) = (self.canvases[ci].tex.w as f32, self.canvases[ci].tex.h as f32);
        let finish = |steps: &mut Vec<Step>, target: TargetRef, draws: Vec<Draw>| {
            steps.push(Step::Pass { target, clear: None, draws });
        };
        match plan {
            FramePlan::Direct(items) => {
                let d = self.plan_items(items, target, wgpu::Color::BLACK, ci, steps, quads, fx);
                finish(steps, target, d);
            }
            FramePlan::Crossfade { from, to, t } => {
                self.ensure_temps(ci);
                let d = self.plan_items(from, TargetRef::TempA(ci), wgpu::Color::TRANSPARENT, ci, steps, quads, fx);
                finish(steps, TargetRef::TempA(ci), d);
                let d = self.plan_items(to, TargetRef::TempB(ci), wgpu::Color::TRANSPARENT, ci, steps, quads, fx);
                finish(steps, TargetRef::TempB(ci), d);
                let ia = quads.len() as u32;
                quads.push(Self::full_quad(cw, ch, 1.0));
                quads.push(Self::full_quad(cw, ch, *t));
                steps.push(Step::Pass {
                    target,
                    clear: Some(wgpu::Color::BLACK),
                    draws: vec![
                        Draw { pipe: Pipe::Over, uniform: ia, tex: Some(TexRef::TempA(ci)), load: None },
                        Draw { pipe: Pipe::Over, uniform: ia + 1, tex: Some(TexRef::TempB(ci)), load: None },
                    ],
                });
            }
            FramePlan::Stinger { from, to, cut, matte, invert } => {
                let have_video = self.sources.contains_key(&STINGER_SOURCE);
                let (color_uv, matte_uv) = matte.uv_rects();
                if *matte == MatteLayout::None || !have_video {
                    let items = if *cut { to } else { from };
                    let mut d = self.plan_items(items, target, wgpu::Color::BLACK, ci, steps, quads, fx);
                    if let Some(q) = self.stinger_quad(color_uv, cw, ch) {
                        d.push(Draw { pipe: Pipe::Over, uniform: quads.len() as u32, tex: Some(TexRef::Source(STINGER_SOURCE)), load: None });
                        quads.push(q);
                    }
                    finish(steps, target, d);
                } else {
                    self.ensure_temps(ci);
                    let d = self.plan_items(from, TargetRef::TempA(ci), wgpu::Color::TRANSPARENT, ci, steps, quads, fx);
                    finish(steps, TargetRef::TempA(ci), d);
                    let d = self.plan_items(to, TargetRef::TempB(ci), wgpu::Color::TRANSPARENT, ci, steps, quads, fx);
                    finish(steps, TargetRef::TempB(ci), d);
                    let ia = quads.len() as u32;
                    quads.push(Self::full_quad(cw, ch, 1.0));
                    let mut draws = vec![Draw { pipe: Pipe::Over, uniform: ia, tex: Some(TexRef::TempA(ci)), load: None }];
                    if let Some(mut q) = self.stinger_quad(matte_uv, cw, ch) {
                        q.mode = if *invert { 1.0 } else { 0.0 };
                        draws.push(Draw {
                            pipe: Pipe::Matte,
                            uniform: quads.len() as u32,
                            tex: Some(TexRef::Source(STINGER_SOURCE)),
                            load: Some(LoadRef::TempB(ci)),
                        });
                        quads.push(q);
                    }
                    if *matte != MatteLayout::MaskOnly {
                        if let Some(q) = self.stinger_quad(color_uv, cw, ch) {
                            draws.push(Draw { pipe: Pipe::Over, uniform: quads.len() as u32, tex: Some(TexRef::Source(STINGER_SOURCE)), load: None });
                            quads.push(q);
                        }
                    }
                    steps.push(Step::Pass { target, clear: Some(wgpu::Color::BLACK), draws });
                }
            }
        }
    }

    // ---- encoding ------------------------------------------------------------

    fn target_tex(&self, t: TargetRef) -> &Tex {
        match t {
            TargetRef::Canvas(i) => &self.canvases[i].tex,
            TargetRef::Staged(i) => &self.canvases[i].staged,
            TargetRef::TempA(i) => &self.canvases[i].temps.as_ref().unwrap().0,
            TargetRef::TempB(i) => &self.canvases[i].temps.as_ref().unwrap().1,
        }
    }

    fn tex_bind(&self, r: TexRef) -> Option<&wgpu::BindGroup> {
        Some(match r {
            TexRef::Source(id) => &self.sources.get(&id)?.tex.bind,
            TexRef::Pool(i) => &self.pool.get(i)?.tex.bind,
            TexRef::TempA(i) => &self.canvases[i].temps.as_ref()?.0.bind,
            TexRef::TempB(i) => &self.canvases[i].temps.as_ref()?.1.bind,
        })
    }

    fn load_bind(&self, r: LoadRef) -> Option<&wgpu::BindGroup> {
        match r {
            LoadRef::Backdrop(i) => self.canvases[i].backdrop.as_ref()?.load_bind.as_ref(),
            LoadRef::TempB(i) => self.canvases[i].temps.as_ref()?.1.load_bind.as_ref(),
        }
    }

    /// Render the given canvases. `readback[i]` requests a CPU copy of
    /// canvas i for encoding (collect it with `poll_readback`).
    pub fn render(&mut self, plans: &[(Canvas, FramePlan)], readback: [bool; 2]) {
        let slots: Vec<(Slot, FramePlan)> = plans.iter().map(|(c, p)| (Slot::program(*c), p.clone())).collect();
        self.render_slots(&slots, readback);
    }

    /// Like `render`, but each plan can target a canvas or its staged twin.
    pub fn render_slots(&mut self, plans: &[(Slot, FramePlan)], readback: [bool; 2]) {
        for p in &mut self.pool {
            p.busy = false;
        }
        let mut steps: Vec<Step> = Vec::new();
        let mut quads: Vec<QuadUniform> = Vec::new();
        let mut fx: Vec<FxUniform> = Vec::new();
        for (slot, plan) in plans {
            self.plan_slot(*slot, plan, &mut steps, &mut quads, &mut fx);
        }
        // Backdrop copies need a texture the size of that canvas.
        for s in &steps {
            if let Step::CopyBackdrop { canvas, .. } = s {
                let ci = *canvas;
                let (w, h) = (self.canvases[ci].tex.w, self.canvases[ci].tex.h);
                if self.canvases[ci].backdrop.as_ref().is_none_or(|b| b.w != w || b.h != h) {
                    let b = self.new_tex(w, h, true, "backdrop");
                    self.canvases[ci].backdrop = Some(b);
                }
            }
        }
        // Drop pooled effect textures nobody used for a few seconds.
        for p in &mut self.pool {
            if !p.busy {
                p.idle_frames += 1;
            }
        }
        if self.pool.iter().any(|p| p.idle_frames > 300) && !steps.iter().any(|s| matches!(s, Step::Effect { .. })) {
            self.pool.retain(|p| p.idle_frames <= 300);
        }

        self.quads.upload(&self.device, &self.queue, &self.quad_bgl, &quads);
        self.fxs.upload(&self.device, &self.queue, &self.fx_bgl, &fx);

        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("weavr-compose") });
        for step in &steps {
            match step {
                Step::Effect { input, output, uniform, lut } => {
                    let Some(src) = self.tex_bind(*input) else { continue };
                    let out = &self.pool[*output].tex;
                    let lut_bind = lut.as_ref().and_then(|p| self.luts.get(p)).and_then(|l| l.as_ref()).map(|l| &l.bind).unwrap_or(&self.dummy_lut);
                    let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("weavr-effect"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &out.view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    rp.set_pipeline(&self.pipes.effect);
                    rp.set_bind_group(0, &self.fxs.bind, &[self.fxs.offset(*uniform)]);
                    rp.set_bind_group(1, src, &[]);
                    rp.set_bind_group(2, lut_bind, &[]);
                    rp.draw(0..3, 0..1);
                }
                Step::CopyBackdrop { target, canvas } => {
                    let src = self.target_tex(*target);
                    let Some(dst) = self.canvases[*canvas].backdrop.as_ref() else { continue };
                    enc.copy_texture_to_texture(
                        wgpu::TexelCopyTextureInfo { texture: &src.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                        wgpu::TexelCopyTextureInfo { texture: &dst.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                        wgpu::Extent3d { width: src.w.min(dst.w), height: src.h.min(dst.h), depth_or_array_layers: 1 },
                    );
                }
                Step::Pass { target, clear, draws } => {
                    if clear.is_none() && draws.is_empty() {
                        continue;
                    }
                    let view = &self.target_tex(*target).view;
                    let load = match clear {
                        Some(c) => wgpu::LoadOp::Clear(*c),
                        None => wgpu::LoadOp::Load,
                    };
                    let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("weavr-pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    for d in draws {
                        let off = self.quads.offset(d.uniform);
                        match d.pipe {
                            Pipe::Shadow => {
                                rp.set_pipeline(&self.pipes.shadow);
                                rp.set_bind_group(0, &self.quads.bind, &[off]);
                            }
                            Pipe::Over => {
                                let Some(t) = d.tex.and_then(|t| self.tex_bind(t)) else { continue };
                                rp.set_pipeline(&self.pipes.over);
                                rp.set_bind_group(0, &self.quads.bind, &[off]);
                                rp.set_bind_group(1, t, &[]);
                            }
                            Pipe::Blend | Pipe::Matte => {
                                let Some(t) = d.tex.and_then(|t| self.tex_bind(t)) else { continue };
                                let Some(l) = d.load.and_then(|l| self.load_bind(l)) else { continue };
                                rp.set_pipeline(if d.pipe == Pipe::Blend { &self.pipes.blend } else { &self.pipes.matte });
                                rp.set_bind_group(0, &self.quads.bind, &[off]);
                                rp.set_bind_group(1, t, &[]);
                                rp.set_bind_group(2, l, &[]);
                            }
                        }
                        rp.draw(0..6, 0..1);
                    }
                }
            }
        }

        // Readback copies.
        let mut queued = Vec::new();
        for c in Canvas::ALL {
            let ci = c.index();
            if !readback[ci] {
                continue;
            }
            let (w, h) = (self.canvases[ci].tex.w, self.canvases[ci].tex.h);
            let padded_row = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
            let ct = &mut self.canvases[ci];
            if ct.staging.len() < STAGING_SLOTS {
                ct.staging.push(Staging {
                    buf: self.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("readback"),
                        size: (padded_row * h) as u64,
                        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                        mapped_at_creation: false,
                    }),
                    state: Arc::new(AtomicU8::new(IDLE)),
                    padded_row,
                    w,
                    h,
                });
            }
            let Some(slot) = ct.staging.iter().position(|s| s.state.load(Ordering::Acquire) == IDLE) else {
                self.dropped_readbacks += 1;
                continue;
            };
            let s = &ct.staging[slot];
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo { texture: &ct.tex.texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyBufferInfo {
                    buffer: &s.buf,
                    layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(s.padded_row), rows_per_image: Some(h) },
                },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            s.state.store(QUEUED, Ordering::Release);
            ct.inflight.push_back(slot);
            queued.push((ci, slot));
        }
        self.queue.submit(Some(enc.finish()));
        for (ci, slot) in queued {
            let s = &self.canvases[ci].staging[slot];
            let state = s.state.clone();
            s.buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                state.store(if r.is_ok() { MAPPED } else { FAILED }, Ordering::Release);
            });
        }
    }

    /// Hand finished readbacks (in order) to `sink`. Non-blocking.
    pub fn poll_readback(&mut self, mut sink: impl FnMut(ReadFrame)) {
        let _ = self.device.poll(wgpu::PollType::Poll);
        for c in Canvas::ALL {
            let ct = &mut self.canvases[c.index()];
            while let Some(&slot) = ct.inflight.front() {
                let s = &ct.staging[slot];
                match s.state.load(Ordering::Acquire) {
                    MAPPED => {
                        let row = (s.w * 4) as usize;
                        let mut data = Vec::with_capacity(row * s.h as usize);
                        if let Ok(view) = s.buf.slice(..).get_mapped_range() {
                            for y in 0..s.h as usize {
                                let off = y * s.padded_row as usize;
                                data.extend_from_slice(&view[off..off + row]);
                            }
                        }
                        s.buf.unmap();
                        s.state.store(IDLE, Ordering::Release);
                        let (w, h) = (s.w, s.h);
                        ct.inflight.pop_front();
                        if data.len() == row * h as usize {
                            sink(ReadFrame { canvas: c, width: w, height: h, data });
                        }
                    }
                    FAILED => {
                        s.state.store(IDLE, Ordering::Release);
                        ct.inflight.pop_front();
                    }
                    _ => break,
                }
            }
        }
    }
}
