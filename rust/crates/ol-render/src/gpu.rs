//! wgpu renderer (WebGPU only; wasm32 only). Draws XYZ tiles then vector
//! fill/stroke.
use crate::clip::{extent_clip_needed, extent_quad, premultiplied, LayerClip};
use crate::images::{image_quad, stage_order, ImageLayerSpec, Stage};
use crate::label::{ImageProvider, TextProvider};
use crate::overlay::{overlay_matrix, Settle, ViewState};
use crate::raster;
use crate::tri;

use crate::shapes::Shapes;
use crate::style::{FeatureStyle, RenderFeature, VectorLayerData};
use crate::tiles::{
    clamp_opacity, plan_layer, same_grid, LayerPlan, TileCache, TileKey, TileLayerSpec,
    LEGACY_LAYER,
};
use ol_core::tilegrid::{TileCoord, TileGrid};
use ol_core::view::View;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 2],
    a: [f32; 4],
}

pub use raster::Style;

struct Tile {
    bind: wgpu::BindGroup,
    _tex: wgpu::Texture,
}

/// An image layer set with `set_image_layers`: its uniform and the one
/// texture it shows (dropped, so freed, when replaced).
struct ImageLayerGpu {
    spec: ImageLayerSpec,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    image: Option<(Tile, [f64; 4])>,
}

/// A tile layer set with `set_tile_layers`, with its own matrix + opacity
/// uniform.
struct TileLayerGpu {
    spec: TileLayerSpec,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    color_pipe: wgpu::RenderPipeline,
    tex_pipe: wgpu::RenderPipeline,
    /// Stencil pipelines for exact rotated layer-extent clipping.
    stencil_write_pipe: wgpu::RenderPipeline,
    color_pipe_clip: wgpu::RenderPipeline,
    tex_pipe_clip: wgpu::RenderPipeline,
    stencil_tex: wgpu::Texture,
    stencil_view: wgpu::TextureView,
    uniform: wgpu::Buffer,
    uniform_bind: wgpu::BindGroup,
    tex_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// Tile textures of all layers, keyed by (layer id, tile coordinate).
    tiles: HashMap<TileKey, Tile>,
    /// LRU + budgets + keys used by the last frame (never evicted).
    cache: TileCache,
    /// Layers set with `set_tile_layers` (ids other than `LEGACY_LAYER`).
    tile_layers: Vec<TileLayerGpu>,
    /// Layers set with `set_image_layers`, drawn with the tile layers.
    image_layers: Vec<ImageLayerGpu>,
    /// Opacity of the legacy layer 0.
    tile_opacity: f32,
    overlay_opacity: f32,
    /// Legacy single overlay (`set_vector`/`set_style`), drawn first.
    vector: Option<Shapes>,
    style: Style,
    /// Layers set with `set_vector_layers`, drawn above the legacy one.
    extra_layers: Vec<VectorLayerData>,
    /// One cached overlay per vector layer, in draw order.
    slots: Vec<Slot>,
    uniform_layout: wgpu::BindGroupLayout,
    /// rearcut-triangulated polygons (vertex-colored, GPU drawn).
    tris: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
    /// Browser-backed icon/text providers (None: icons and labels skipped).
    images: Option<Rc<dyn ImageProvider>>,
    text: Option<Rc<dyn TextProvider>>,
    /// Device pixels per CSS pixel for icon/label scaling.
    pixel_ratio: f32,
    /// Per tile/image layer id: this frame's clip (see `set_layer_clips`).
    clips: HashMap<u32, LayerClip>,
    /// Clips of the `set_vector_layers` layers, same order.
    vector_clips: Vec<LayerClip>,
}

/// Cached state of one vector layer.
struct Slot {
    data: VectorLayerData,
    /// Opacity comes from `Renderer::overlay_opacity` instead of `data`.
    legacy: bool,
    overlay: Option<Overlay>,
    /// View the overlay texture was rasterized for.
    view: Option<ViewState>,
    settle: Settle,
    dirty: bool,
    /// Icons were skipped last pass because their image was loading.
    pending_images: bool,
    /// Image provider generation seen by the last pass.
    image_gen: u64,
    /// Per-frame matrix + opacity placing the cached quad.
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

struct Overlay {
    bind: wgpu::BindGroup,
    tex: wgpu::Texture,
    quad: wgpu::Buffer,
}

impl Renderer {
    pub async fn new(canvas: web_sys::HtmlCanvasElement) -> Result<Self, String> {
        let (w, h) = (canvas.width().max(1), canvas.height().max(1));
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::BROWSER_WEBGPU,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
            .map_err(|e| e.to_string())?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                compatible_surface: Some(&surface),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("WebGPU adapter not available: {e}"))?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await
            .map_err(|e| e.to_string())?;
        let format = surface.get_capabilities(&adapter).formats[0];
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: w,
            height: h,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let ubl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let tex_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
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
            ],
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 80,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &ubl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4];
        let stencil_face =
            |cmp: wgpu::CompareFunction, pass_op: wgpu::StencilOperation| wgpu::StencilFaceState {
                compare: cmp,
                fail_op: wgpu::StencilOperation::Keep,
                depth_fail_op: wgpu::StencilOperation::Keep,
                pass_op,
            };
        let ds_always = wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Stencil8,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState {
                front: stencil_face(wgpu::CompareFunction::Always, wgpu::StencilOperation::Keep),
                back: stencil_face(wgpu::CompareFunction::Always, wgpu::StencilOperation::Keep),
                read_mask: 0xff,
                write_mask: 0x00,
            },
            bias: wgpu::DepthBiasState::default(),
        };
        let ds_write = wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Stencil8,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState {
                front: stencil_face(
                    wgpu::CompareFunction::Always,
                    wgpu::StencilOperation::Replace,
                ),
                back: stencil_face(
                    wgpu::CompareFunction::Always,
                    wgpu::StencilOperation::Replace,
                ),
                read_mask: 0xff,
                write_mask: 0xff,
            },
            bias: wgpu::DepthBiasState::default(),
        };
        let ds_test = wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Stencil8,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState {
                front: stencil_face(wgpu::CompareFunction::Equal, wgpu::StencilOperation::Keep),
                back: stencil_face(wgpu::CompareFunction::Equal, wgpu::StencilOperation::Keep),
                read_mask: 0xff,
                write_mask: 0x00,
            },
            bias: wgpu::DepthBiasState::default(),
        };
        let mk = |layouts: &[Option<&wgpu::BindGroupLayout>],
                  fs: &str,
                  ds: wgpu::DepthStencilState,
                  write_mask: wgpu::ColorWrites| {
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: layouts,
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attrs,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(ds),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let color_pipe = mk(
            &[Some(&ubl)],
            "fs_color",
            ds_always.clone(),
            wgpu::ColorWrites::ALL,
        );
        let tex_pipe = mk(
            &[Some(&ubl), Some(&tex_layout)],
            "fs_tex",
            ds_always,
            wgpu::ColorWrites::ALL,
        );
        let stencil_write_pipe = mk(
            &[Some(&ubl)],
            "fs_color",
            ds_write,
            wgpu::ColorWrites::empty(),
        );
        let color_pipe_clip = mk(
            &[Some(&ubl)],
            "fs_color",
            ds_test.clone(),
            wgpu::ColorWrites::ALL,
        );
        let tex_pipe_clip = mk(
            &[Some(&ubl), Some(&tex_layout)],
            "fs_tex",
            ds_test,
            wgpu::ColorWrites::ALL,
        );
        let (stencil_tex, stencil_view) = Self::make_stencil(&device, w, h);
        Ok(Self {
            surface,
            device,
            queue,
            config,
            color_pipe,
            tex_pipe,
            stencil_write_pipe,
            color_pipe_clip,
            tex_pipe_clip,
            stencil_tex,
            stencil_view,
            uniform,
            uniform_bind,
            tex_layout,
            sampler,
            tiles: HashMap::new(),
            cache: TileCache::default(),
            tile_layers: Vec::new(),
            image_layers: Vec::new(),
            tile_opacity: 1.0,
            overlay_opacity: 1.0,
            vector: None,
            style: Style::default(),
            extra_layers: Vec::new(),
            slots: Vec::new(),
            uniform_layout: ubl,
            tris: None,
            images: None,
            text: None,
            pixel_ratio: web_sys::window().map_or(1.0, |w| w.device_pixel_ratio() as f32),
            clips: HashMap::new(),
            vector_clips: Vec::new(),
        })
    }

    /// Per-frame draw options: hidden layers, extent scissors and
    /// backgrounds. `layers` is keyed by tile/image layer id (missing: draw
    /// normally); `vectors` follows the `set_vector_layers` order (missing
    /// entries draw normally). Scissors are in framebuffer pixels.
    pub fn set_layer_clips(&mut self, layers: HashMap<u32, LayerClip>, vectors: Vec<LayerClip>) {
        self.clips = layers;
        self.vector_clips = vectors;
    }

    /// Install the icon image and label text providers; re-rasterizes all
    /// vector layers.
    pub fn set_providers(
        &mut self,
        images: Option<Rc<dyn ImageProvider>>,
        text: Option<Rc<dyn TextProvider>>,
    ) {
        self.images = images;
        self.text = text;
        for s in &mut self.slots {
            s.dirty = true;
        }
    }

    fn slot_stale(&self, s: &Slot) -> bool {
        s.pending_images
            && self
                .images
                .as_ref()
                .is_some_and(|p| p.generation() != s.image_gen)
    }

    /// Replace the GeoJSON shapes; triggers a re-rasterization.
    pub fn set_vector(&mut self, shapes: Shapes) {
        self.vector = Some(shapes);
        self.rebuild_slots();
    }

    /// Replace all independent vector layers. Each has its own cached
    /// overlay texture and opacity; they are composited in order above the
    /// tiles (and above the legacy `set_vector` overlay).
    pub fn set_vector_layers(&mut self, layers: Vec<VectorLayerData>) {
        self.extra_layers = layers;
        self.rebuild_slots();
    }

    /// Replace one layer set with `set_vector_layers` in place (index among
    /// those layers), re-rasterizing only that slot. False when out of range.
    pub fn update_vector_layer(&mut self, index: usize, data: VectorLayerData) -> bool {
        if index >= self.extra_layers.len() {
            return false;
        }
        let offset = self.slots.len().saturating_sub(self.extra_layers.len());
        self.extra_layers[index] = data.clone();
        if let Some(s) = self.slots.get_mut(offset + index) {
            s.data = data;
            s.dirty = true;
        }
        true
    }

    fn rebuild_slots(&mut self) {
        let mut datas: Vec<(bool, VectorLayerData)> = Vec::new();
        if let Some(shapes) = &self.vector {
            datas.push((
                true,
                VectorLayerData {
                    features: vec![RenderFeature {
                        shapes: shapes.clone(),
                        style: vec![FeatureStyle::from(&self.style)],
                        ..Default::default()
                    }],
                    opacity: 1.0,
                },
            ));
        }
        datas.extend(self.extra_layers.iter().cloned().map(|d| (false, d)));
        let slots = datas
            .into_iter()
            .map(|(legacy, data)| {
                let uniform = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: 80,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &self.uniform_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    }],
                });
                Slot {
                    data,
                    legacy,
                    overlay: None,
                    view: None,
                    settle: Settle::default(),
                    dirty: true,
                    pending_images: false,
                    image_gen: 0,
                    uniform,
                    bind,
                }
            })
            .collect();
        self.slots = slots;
    }

    /// Opacity of the tile layer, clamped to 0..=1 (default 1).
    pub fn set_tile_opacity(&mut self, o: f32) {
        self.tile_opacity = clamp_opacity(o);
    }

    pub fn tile_opacity(&self) -> f32 {
        self.tile_opacity
    }

    /// Opacity applied when compositing the vector overlay texture, on top
    /// of any style alpha (default 1).
    pub fn set_overlay_opacity(&mut self, o: f32) {
        self.overlay_opacity = clamp_opacity(o);
    }

    pub fn overlay_opacity(&self) -> f32 {
        self.overlay_opacity
    }

    /// Set the per-layer tile texture limit (at least 1). Tiles of the
    /// current frame are never evicted, so a layer may temporarily exceed it.
    pub fn set_max_tiles(&mut self, n: usize) {
        self.cache.max_layer = n.max(1);
        self.evict_tiles();
    }

    pub fn max_tiles(&self) -> usize {
        self.cache.max_layer
    }

    /// Set the limit shared by all layers (at least 1).
    pub fn set_max_total_tiles(&mut self, n: usize) {
        self.cache.max_total = n.max(1);
        self.evict_tiles();
    }

    fn evict_tiles(&mut self) {
        for k in self.cache.evict() {
            self.tiles.remove(&k);
        }
    }

    fn new_uniform(&self) -> (wgpu::Buffer, wgpu::BindGroup) {
        let uniform = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 80,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        (uniform, bind)
    }

    /// Replace the tile layers (ids other than `LEGACY_LAYER`, which is
    /// reserved for the single-layer API; such specs are ignored). Layers
    /// that disappear lose their tiles; a layer whose grid changed also
    /// loses them. Existing layers keep their cached tiles, opacity,
    /// visibility and z are updated in place.
    pub fn set_tile_layers(&mut self, specs: Vec<TileLayerSpec>) {
        let mut old = std::mem::take(&mut self.tile_layers);
        let mut out: Vec<TileLayerGpu> = Vec::new();
        for spec in specs {
            if spec.id == LEGACY_LAYER || out.iter().any(|l| l.spec.id == spec.id) {
                continue;
            }
            match old.iter().position(|l| l.spec.id == spec.id) {
                Some(i) => {
                    let mut l = old.remove(i);
                    if !same_grid(&l.spec.grid, &spec.grid) {
                        self.drop_layer_tiles(spec.id);
                    }
                    l.spec = spec;
                    out.push(l);
                }
                None => {
                    let (uniform, bind) = self.new_uniform();
                    out.push(TileLayerGpu {
                        spec,
                        uniform,
                        bind,
                    });
                }
            }
        }
        for l in old {
            self.drop_layer_tiles(l.spec.id);
        }
        self.tile_layers = out;
    }

    /// Replace the image layers. Layers that disappear lose their image;
    /// existing ones keep it (opacity, visibility and z update in place).
    pub fn set_image_layers(&mut self, specs: Vec<ImageLayerSpec>) {
        let mut old = std::mem::take(&mut self.image_layers);
        let mut out: Vec<ImageLayerGpu> = Vec::new();
        for spec in specs {
            if out.iter().any(|l| l.spec.id == spec.id) {
                continue;
            }
            match old.iter().position(|l| l.spec.id == spec.id) {
                Some(i) => {
                    let mut l = old.remove(i);
                    l.spec = spec;
                    out.push(l);
                }
                None => {
                    let (uniform, bind) = self.new_uniform();
                    out.push(ImageLayerGpu {
                        spec,
                        uniform,
                        bind,
                        image: None,
                    });
                }
            }
        }
        self.image_layers = out;
    }

    /// Whether image layer `id` currently shows an image.
    pub fn has_layer_image(&self, id: u32) -> bool {
        self.image_layers
            .iter()
            .any(|l| l.spec.id == id && l.image.is_some())
    }

    /// Drop the image of a layer (its texture is freed).
    pub fn clear_layer_image(&mut self, id: u32) {
        if let Some(l) = self.image_layers.iter_mut().find(|l| l.spec.id == id) {
            l.image = None;
        }
    }

    /// Show `bitmap` over `extent` in image layer `id`, replacing (and
    /// freeing) the previous image. Ignored for unknown layers (a stale
    /// response).
    pub fn set_layer_image(&mut self, id: u32, extent: [f64; 4], bitmap: web_sys::ImageBitmap) {
        if !self.image_layers.iter().any(|l| l.spec.id == id) {
            return;
        }
        let tile = self.upload_bitmap(bitmap);
        if let Some(l) = self.image_layers.iter_mut().find(|l| l.spec.id == id) {
            l.image = Some((tile, extent));
        }
    }

    fn drop_layer_tiles(&mut self, id: u32) {
        for k in self.cache.remove_layer(id) {
            self.tiles.remove(&k);
        }
    }

    /// Remove a tile layer and free its tiles. Layer 0 only loses its tiles.
    pub fn remove_layer(&mut self, id: u32) {
        self.tile_layers.retain(|l| l.spec.id != id);
        self.drop_layer_tiles(id);
    }

    /// Drop the cached tiles of a layer (for example after a url change).
    pub fn clear_layer_tiles(&mut self, id: u32) {
        self.drop_layer_tiles(id);
    }

    /// Number of cached tile textures of `layer`.
    pub fn layer_tile_count(&self, layer: u32) -> usize {
        self.cache.layer_len(layer)
    }

    pub fn set_style(&mut self, style: Style) {
        self.style = style;
        self.rebuild_slots();
    }

    /// Vector-tile-style path: triangulate polygons (exterior + holes, map
    /// coordinates) with rearcut and upload as an indexed triangle mesh with
    /// a single premultiplied color. Not used by the GeoJSON layer.
    pub fn set_triangles(&mut self, polys: &[Vec<Vec<[f64; 2]>>], color: [f32; 4]) {
        let mut verts: Vec<Vertex> = Vec::new();
        let mut idx: Vec<u32> = Vec::new();
        for p in polys {
            let rings: Vec<Vec<[f32; 2]>> = p
                .iter()
                .map(|r| r.iter().map(|q| [q[0] as f32, q[1] as f32]).collect())
                .collect();
            let (v, i) = tri::triangulate_polygon(&rings);
            let base = verts.len() as u32;
            verts.extend(v.iter().map(|q| Vertex { pos: *q, a: color }));
            idx.extend(i.iter().map(|x| x + base));
        }
        self.tris = if idx.is_empty() {
            None
        } else {
            let vb = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: bytemuck::cast_slice(&verts),
                    usage: wgpu::BufferUsages::VERTEX,
                });
            let ib = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: bytemuck::cast_slice(&idx),
                    usage: wgpu::BufferUsages::INDEX,
                });
            Some((vb, ib, idx.len() as u32))
        };
    }

    /// True while the cached overlay is stale for the latest view and a
    /// further frame is needed so it can re-rasterize once the view settles.
    /// Hosts should keep requesting frames while this is true.
    pub fn overlay_pending(&self) -> bool {
        self.slots
            .iter()
            .any(|s| s.settle.pending() || self.slot_stale(s))
    }

    /// Re-rasterize each layer's overlay when data/size changed or the view
    /// has been still for `SETTLE_MS`; otherwise the cached textures are
    /// drawn transformed to the current view.
    fn update_overlays(&mut self, view: &View, now_ms: f64) {
        let mut slots = std::mem::take(&mut self.slots);
        for slot in &mut slots {
            self.update_slot(slot, view, now_ms);
        }
        self.slots = slots;
    }

    fn update_slot(&self, slot: &mut Slot, view: &View, now_ms: f64) {
        let (w, h) = (self.config.width, self.config.height);
        let c = view.center();
        let key = [
            c[0],
            c[1],
            view.resolution(),
            view.rotation(),
            w as f64,
            h as f64,
        ];
        let dirty = slot.dirty || self.slot_stale(slot);
        if !slot.settle.should_rasterize(key, now_ms, dirty) {
            return;
        }
        slot.dirty = false;
        slot.view = Some(ViewState {
            center: c,
            resolution: view.resolution(),
            rotation: view.rotation(),
        });
        let ctx = raster::RasterCtx {
            images: self.images.as_deref(),
            text: self.text.as_deref(),
            ratio: self.pixel_ratio,
        };
        let Some((pm, rep)) =
            raster::rasterize_features_with(&slot.data.features, view, w, h, &ctx)
        else {
            return;
        };
        slot.pending_images = rep.pending_images > 0;
        slot.image_gen = rep.image_generation;
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        if slot.overlay.as_ref().map(|o| o.tex.size()) != Some(size) {
            let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let tv = tex.create_view(&Default::default());
            let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.tex_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&tv),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            let q = |x: f32, y: f32, u: f32, v: f32| Vertex {
                pos: [x, y],
                a: [u, v, 0.0, 0.0],
            };
            let quad = [
                q(-1.0, 1.0, 0.0, 0.0),
                q(-1.0, -1.0, 0.0, 1.0),
                q(1.0, 1.0, 1.0, 0.0),
                q(1.0, 1.0, 1.0, 0.0),
                q(-1.0, -1.0, 0.0, 1.0),
                q(1.0, -1.0, 1.0, 1.0),
            ];
            let quad = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: bytemuck::cast_slice(&quad),
                    usage: wgpu::BufferUsages::VERTEX,
                });
            slot.overlay = Some(Overlay { bind, tex, quad });
        }
        if let Some(o) = &slot.overlay {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &o.tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                pm.data(), // premultiplied RGBA8
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * w),
                    rows_per_image: Some(h),
                },
                size,
            );
        }
    }

    fn make_stencil(device: &wgpu::Device, w: u32, h: u32) -> (wgpu::Texture, wgpu::TextureView) {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("extent-stencil"),
            size: wgpu::Extent3d {
                width: w.max(1),
                height: h.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Stencil8,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = tex.create_view(&Default::default());
        (tex, view)
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        self.config.width = w.max(1);
        self.config.height = h.max(1);
        self.surface.configure(&self.device, &self.config);
        let (st, sv) = Self::make_stencil(&self.device, self.config.width, self.config.height);
        self.stencil_tex = st;
        self.stencil_view = sv;
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Whether the legacy layer 0 has tile `t`.
    pub fn has_tile(&self, t: &TileCoord) -> bool {
        self.has_layer_tile(LEGACY_LAYER, t)
    }

    pub fn has_layer_tile(&self, layer: u32, t: &TileCoord) -> bool {
        self.tiles.contains_key(&TileKey { layer, coord: *t })
    }

    /// Add a tile to the legacy layer 0.
    pub fn add_tile(&mut self, t: TileCoord, bitmap: web_sys::ImageBitmap) {
        self.add_layer_tile(LEGACY_LAYER, t, bitmap);
    }

    /// Upload a tile for `layer`. The bitmap is dropped when the layer is
    /// neither layer 0 nor set with `set_tile_layers` (stale response).
    pub fn add_layer_tile(&mut self, layer: u32, t: TileCoord, bitmap: web_sys::ImageBitmap) {
        if layer != LEGACY_LAYER && !self.tile_layers.iter().any(|l| l.spec.id == layer) {
            return;
        }
        let tile = self.upload_bitmap(bitmap);
        let key = TileKey { layer, coord: t };
        self.tiles.insert(key, tile);
        self.cache.insert(key);
        self.evict_tiles();
    }

    /// Upload a bitmap as a texture with its bind group.
    fn upload_bitmap(&self, bitmap: web_sys::ImageBitmap) -> Tile {
        let (w, h) = (bitmap.width(), bitmap.height());
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.queue.copy_external_image_to_texture(
            &wgpu::CopyExternalImageSourceInfo {
                source: wgpu::ExternalImageSource::ImageBitmap(bitmap),
                origin: wgpu::Origin2d::ZERO,
                flip_y: false,
            },
            wgpu::CopyExternalImageDestInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
                color_space: wgpu::PredefinedColorSpace::Srgb,
                premultiplied_alpha: true,
            },
            size,
        );
        let view = tex.create_view(&Default::default());
        let bind = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.tex_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Tile { bind, _tex: tex }
    }

    fn buf(&self, v: &[Vertex]) -> Option<wgpu::Buffer> {
        if v.is_empty() {
            return None;
        }
        Some(
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: None,
                    contents: bytemuck::cast_slice(v),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
        )
    }

    /// Draw one frame. `tile_ids` are the visible tiles (already requested).
    /// Uses the browser clock for the overlay settle timer.
    pub fn render(&mut self, view: &View, grid: &TileGrid, tile_ids: &[TileCoord]) {
        let now = web_sys::window()
            .and_then(|w| w.performance())
            .map_or(0.0, |p| p.now());
        self.render_at(view, grid, tile_ids, now);
    }

    /// Like `render` with an explicit timestamp in milliseconds.
    pub fn render_at(&mut self, view: &View, grid: &TileGrid, tile_ids: &[TileCoord], now_ms: f64) {
        self.render_layers_at(view, Some((grid, tile_ids)), &[], now_ms);
    }

    /// Like `render_layers_at`, using the browser clock.
    pub fn render_layers(
        &mut self,
        view: &View,
        legacy: Option<(&TileGrid, &[TileCoord])>,
        wanted: &[(u32, Vec<TileCoord>)],
    ) {
        let now = web_sys::window()
            .and_then(|w| w.performance())
            .map_or(0.0, |p| p.now());
        self.render_layers_at(view, legacy, wanted, now);
    }

    /// Draw one frame. Order, bottom to top: the legacy layer 0 (if
    /// `legacy` is given), the `set_tile_layers` layers by `draw_order`
    /// (z, then list order), the triangle mesh, the vector slots. `wanted`
    /// lists the visible tiles per layer id; layers missing from it draw
    /// nothing.
    pub fn render_layers_at(
        &mut self,
        view: &View,
        legacy: Option<(&TileGrid, &[TileCoord])>,
        wanted: &[(u32, Vec<TileCoord>)],
        now_ms: f64,
    ) {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return,
            _ => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
        };
        let (w, h) = (self.config.width as f64, self.config.height as f64);
        let m = view.clip_matrix(w, h);
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::cast_slice(&m));
        self.queue.write_buffer(
            &self.uniform,
            64,
            bytemuck::cast_slice(&[self.tile_opacity, 0.0, 0.0, 0.0]),
        );
        for l in &self.tile_layers {
            self.queue
                .write_buffer(&l.uniform, 0, bytemuck::cast_slice(&m));
            self.queue.write_buffer(
                &l.uniform,
                64,
                bytemuck::cast_slice(&[clamp_opacity(l.spec.opacity), 0.0, 0.0, 0.0]),
            );
        }

        for l in &self.image_layers {
            self.queue
                .write_buffer(&l.uniform, 0, bytemuck::cast_slice(&m));
            self.queue.write_buffer(
                &l.uniform,
                64,
                bytemuck::cast_slice(&[clamp_opacity(l.spec.opacity), 0.0, 0.0, 0.0]),
            );
        }

        self.update_overlays(view, now_ms);
        let cur = ViewState {
            center: view.center(),
            resolution: view.resolution(),
            rotation: view.rotation(),
        };
        for slot in &self.slots {
            let op = if slot.legacy {
                self.overlay_opacity
            } else {
                clamp_opacity(slot.data.opacity)
            };
            self.queue.write_buffer(
                &slot.uniform,
                64,
                bytemuck::cast_slice(&[op, 0.0, 0.0, 0.0]),
            );
            if let Some(rv) = &slot.view {
                let om = overlay_matrix(rv, &cur, w, h);
                self.queue
                    .write_buffer(&slot.uniform, 0, bytemuck::cast_slice(&om));
            }
        }

        // Plan each tile layer, bottom first: legacy layer 0, then the
        // set_tile_layers layers in `draw_order`. Per layer a missing tile
        // is drawn from its nearest cached ancestor of the same layer;
        // fallbacks first so real tiles cover them. One quad per wanted
        // tile, so a layer never blends over itself.
        // (layer id, grid, plan, uniform bind group index: None = legacy)
        let mut plans: Vec<(u32, TileGrid, LayerPlan, Option<usize>)> = Vec::new();
        // Stage order: index into `plans` or into `image_layers`.
        let mut seq: Vec<Result<usize, usize>> = Vec::new();
        if let Some((grid, ids)) = legacy {
            let plan = plan_layer(grid, ids, |c| self.has_layer_tile(LEGACY_LAYER, c));
            plans.push((LEGACY_LAYER, grid.clone(), plan, None));
            seq.push(Ok(0));
        }
        let specs: Vec<TileLayerSpec> = self.tile_layers.iter().map(|l| l.spec.clone()).collect();
        let ispecs: Vec<ImageLayerSpec> =
            self.image_layers.iter().map(|l| l.spec.clone()).collect();
        // Tile and image layers share one stage ordered by z.
        for st in stage_order(&specs, &ispecs) {
            match st {
                Stage::Image(j) => seq.push(Err(j)),
                Stage::Tile(i) => {
                    let id = specs[i].id;
                    let Some((_, ids)) = wanted.iter().find(|w| w.0 == id) else {
                        continue;
                    };
                    let plan = plan_layer(&specs[i].grid, ids, |c| self.has_layer_tile(id, c));
                    plans.push((id, specs[i].grid.clone(), plan, Some(i)));
                    seq.push(Ok(plans.len() - 1));
                }
            }
        }
        let mut used: HashSet<TileKey> = HashSet::new();
        for (id, _, plan, _) in &plans {
            used.extend(
                plan.used()
                    .into_iter()
                    .map(|coord| TileKey { layer: *id, coord }),
            );
        }
        self.cache.begin_frame(used);
        self.evict_tiles();

        // (uniform bind, [(quad buffer, tile bind)], clip, background quad)
        // per layer, bottom first.
        let mut layer_draws = Vec::new();
        for s in &seq {
            let (id, grid, plan, ui) = match s {
                Ok(p) => &plans[*p],
                Err(j) => {
                    let l = &self.image_layers[*j];
                    let clip = self.clips.get(&l.spec.id).copied().unwrap_or_default();
                    let mut draws = Vec::new();
                    if let (Some((tile, ext)), false) = (&l.image, clip.hidden) {
                        let quad: Vec<Vertex> = image_quad(ext)
                            .iter()
                            .map(|q| Vertex {
                                pos: [q[0], q[1]],
                                a: [q[2], q[3], 0.0, 0.0],
                            })
                            .collect();
                        if let Some(b) = self.buf(&quad) {
                            draws.push((b, &tile.bind));
                        }
                    }
                    layer_draws.push((&l.bind, draws, clip, None));
                    continue;
                }
            };
            let clip = self.clips.get(id).copied().unwrap_or_default();
            let jobs = plan
                .fallbacks
                .iter()
                .map(|(t, a, uv)| (*t, *a, *uv))
                .chain(plan.direct.iter().map(|t| (*t, *t, [0.0, 0.0, 1.0, 1.0])));
            let mut draws = Vec::new();
            for (t, src, uv) in jobs {
                if clip.hidden {
                    break;
                }
                if let Some(tile) = self.tiles.get(&TileKey {
                    layer: *id,
                    coord: src,
                }) {
                    let e = grid.tile_extent(t);
                    let v = |x: f64, y: f64, u: f32, vv: f32| Vertex {
                        pos: [x as f32, y as f32],
                        a: [u, vv, 0.0, 0.0],
                    };
                    let quad = [
                        v(e[0], e[3], uv[0], uv[1]),
                        v(e[0], e[1], uv[0], uv[3]),
                        v(e[2], e[3], uv[2], uv[1]),
                        v(e[2], e[3], uv[2], uv[1]),
                        v(e[0], e[1], uv[0], uv[3]),
                        v(e[2], e[1], uv[2], uv[3]),
                    ];
                    if let Some(b) = self.buf(&quad) {
                        draws.push((b, &tile.bind));
                    }
                }
            }
            // The background covers the layer extent, else the viewport
            // (a quad of the visible extent), under the layer's tiles.
            let bg = match (clip.hidden, clip.background) {
                (false, Some(c)) => {
                    // Same viewport as the clip matrix above.
                    let ext = clip.extent.unwrap_or_else(|| view.calculate_extent(w, h));
                    let op = match ui {
                        Some(i) => clamp_opacity(self.tile_layers[*i].spec.opacity),
                        None => self.tile_opacity,
                    };
                    let pm = premultiplied(c, op);
                    let verts: Vec<Vertex> = extent_quad(&ext)
                        .iter()
                        .map(|p| Vertex { pos: *p, a: pm })
                        .collect();
                    self.buf(&verts)
                }
                _ => None,
            };
            let ub = match ui {
                None => &self.uniform_bind,
                Some(i) => &self.tile_layers[*i].bind,
            };
            layer_draws.push((ub, draws, clip, bg));
        }

        // Backgrounds of vector layers (painted under the layer's overlay in
        // view space, at the layer opacity), one per slot.
        let voffset = self.slots.len().saturating_sub(self.extra_layers.len());
        let vbgs: Vec<Option<wgpu::Buffer>> = self
            .slots
            .iter()
            .enumerate()
            .map(|(i, slot)| {
                let clip = i
                    .checked_sub(voffset)
                    .and_then(|k| self.vector_clips.get(k))
                    .copied()
                    .unwrap_or_default();
                match (clip.hidden, clip.background) {
                    (false, Some(c)) => {
                        let ext = clip.extent.unwrap_or_else(|| view.calculate_extent(w, h));
                        let pm = premultiplied(c, clamp_opacity(slot.data.opacity));
                        let verts: Vec<Vertex> = extent_quad(&ext)
                            .iter()
                            .map(|p| Vertex { pos: *p, a: pm })
                            .collect();
                        self.buf(&verts)
                    }
                    _ => None,
                }
            })
            .collect();

        let tv = frame.texture.create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &tv,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.stencil_view,
                    depth_ops: None,
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Discard,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut next_stencil_ref: u32 = 1;
            let full = [0, 0, self.config.width, self.config.height];
            let set_clip = |pass: &mut wgpu::RenderPass<'_>, c: &LayerClip| {
                let s = c.scissor.unwrap_or(full);
                pass.set_scissor_rect(s[0], s[1], s[2], s[3]);
            };
            let rot = view.rotation();
            let mut mask_bufs: Vec<wgpu::Buffer> = Vec::new();
            for (_ub, _draws, clip, _bg) in &layer_draws {
                if extent_clip_needed(rot, clip.extent) {
                    if let Some(ext) = clip.extent {
                        let verts: Vec<Vertex> = extent_quad(&ext)
                            .iter()
                            .map(|p| Vertex {
                                pos: *p,
                                a: [0.0; 4],
                            })
                            .collect();
                        if let Some(b) = self.buf(&verts) {
                            mask_bufs.push(b);
                        }
                    }
                }
            }
            let offset_v = self.slots.len().saturating_sub(self.extra_layers.len());
            let mut vmask_bufs: Vec<Option<wgpu::Buffer>> = Vec::with_capacity(self.slots.len());
            for (i, _slot) in self.slots.iter().enumerate() {
                let clip = i
                    .checked_sub(offset_v)
                    .and_then(|k| self.vector_clips.get(k))
                    .copied()
                    .unwrap_or_default();
                let mb = if !clip.hidden && extent_clip_needed(rot, clip.extent) {
                    clip.extent.and_then(|ext| {
                        let verts: Vec<Vertex> = extent_quad(&ext)
                            .iter()
                            .map(|p| Vertex {
                                pos: *p,
                                a: [0.0; 4],
                            })
                            .collect();
                        self.buf(&verts)
                    })
                } else {
                    None
                };
                vmask_bufs.push(mb);
            }
            let mut mask_idx = 0usize;
            for (ub, draws, clip, bg) in &layer_draws {
                set_clip(&mut pass, clip);
                let use_stencil = extent_clip_needed(rot, clip.extent)
                    && mask_idx < mask_bufs.len()
                    && next_stencil_ref < 256;
                if use_stencil {
                    pass.set_stencil_reference(next_stencil_ref);
                    pass.set_pipeline(&self.stencil_write_pipe);
                    pass.set_bind_group(0, &self.uniform_bind, &[]);
                    pass.set_vertex_buffer(0, mask_bufs[mask_idx].slice(..));
                    pass.draw(0..6, 0..1);
                    mask_idx += 1;
                    next_stencil_ref += 1;
                }
                let cp = if use_stencil {
                    &self.color_pipe_clip
                } else {
                    &self.color_pipe
                };
                let tp = if use_stencil {
                    &self.tex_pipe_clip
                } else {
                    &self.tex_pipe
                };
                if let Some(b) = bg {
                    pass.set_pipeline(cp);
                    pass.set_bind_group(0, *ub, &[]);
                    pass.set_vertex_buffer(0, b.slice(..));
                    pass.draw(0..6, 0..1);
                }
                pass.set_pipeline(tp);
                pass.set_bind_group(0, *ub, &[]);
                for (b, bind) in draws {
                    pass.set_bind_group(1, *bind, &[]);
                    pass.set_vertex_buffer(0, b.slice(..));
                    pass.draw(0..6, 0..1);
                }
            }
            pass.set_scissor_rect(full[0], full[1], full[2], full[3]);
            if let Some((vb, ib, n)) = &self.tris {
                pass.set_pipeline(&self.color_pipe);
                pass.set_bind_group(0, &self.uniform_bind, &[]);
                pass.set_vertex_buffer(0, vb.slice(..));
                pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..*n, 0, 0..1);
            }
            // Rasterized vector layers, composited over the tiles in order.
            let offset = self.slots.len().saturating_sub(self.extra_layers.len());
            for (i, slot) in self.slots.iter().enumerate() {
                let clip = i
                    .checked_sub(offset)
                    .and_then(|k| self.vector_clips.get(k))
                    .copied()
                    .unwrap_or_default();
                if clip.hidden {
                    continue;
                }
                set_clip(&mut pass, &clip);
                let use_stencil = vmask_bufs[i].is_some() && next_stencil_ref < 256;
                if use_stencil {
                    pass.set_stencil_reference(next_stencil_ref);
                    pass.set_pipeline(&self.stencil_write_pipe);
                    pass.set_bind_group(0, &self.uniform_bind, &[]);
                    pass.set_vertex_buffer(0, vmask_bufs[i].as_ref().unwrap().slice(..));
                    pass.draw(0..6, 0..1);
                    next_stencil_ref += 1;
                }
                let cp = if use_stencil {
                    &self.color_pipe_clip
                } else {
                    &self.color_pipe
                };
                let tp = if use_stencil {
                    &self.tex_pipe_clip
                } else {
                    &self.tex_pipe
                };
                if let Some(Some(b)) = vbgs.get(i) {
                    pass.set_pipeline(cp);
                    pass.set_bind_group(0, &self.uniform_bind, &[]);
                    pass.set_vertex_buffer(0, b.slice(..));
                    pass.draw(0..6, 0..1);
                }
                if let Some(o) = &slot.overlay {
                    pass.set_pipeline(tp);
                    pass.set_bind_group(0, &slot.bind, &[]);
                    pass.set_bind_group(1, &o.bind, &[]);
                    pass.set_vertex_buffer(0, o.quad.slice(..));
                    pass.draw(0..6, 0..1);
                }
            }
        }
        self.queue.submit([enc.finish()]);
        self.queue.present(frame);
    }
}
