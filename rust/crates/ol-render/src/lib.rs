//! wgpu renderer (WebGPU only). Draws XYZ tiles then vector fill/stroke.
//! NOTE: written against wgpu 22 without a toolchain in the authoring
//! environment; it has not been compiled or run. See PHASE0_REPORT.md.
pub mod raster;
pub mod tess;
pub mod tri;

use ol_core::tilegrid::{TileCoord, TileGrid};
use ol_core::view::View;
use ol_geom::Shapes;
use std::collections::HashMap;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 2],
    a: [f32; 4],
}

pub struct Style {
    pub fill: [f32; 4],
    pub stroke: [f32; 4],
    /// Stroke width in CSS pixels.
    pub stroke_width: f64,
}

struct Tile {
    bind: wgpu::BindGroup,
    _tex: wgpu::Texture,
}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    color_pipe: wgpu::RenderPipeline,
    tex_pipe: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    uniform_bind: wgpu::BindGroup,
    tex_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    tiles: HashMap<TileCoord, Tile>,
    pub vector: Option<Shapes>,
    pub style: Style,
}

impl Renderer {
    pub async fn new(canvas: web_sys::HtmlCanvasElement) -> Result<Self, String> {
        let (w, h) = (canvas.width().max(1), canvas.height().max(1));
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::BROWSER_WEBGPU,
            ..Default::default()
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
            .ok_or("WebGPU adapter not available")?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default(), None)
            .await
            .map_err(|e| e.to_string())?;
        let format = surface.get_capabilities(&adapter).formats[0];
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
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
                visibility: wgpu::ShaderStages::VERTEX,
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
            size: 64,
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
        let mk = |layouts: &[&wgpu::BindGroupLayout], fs: &str| {
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: layouts,
                push_constant_ranges: &[],
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: "vs",
                    compilation_options: Default::default(),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attrs,
                    }],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: fs,
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let color_pipe = mk(&[&ubl], "fs_color");
        let tex_pipe = mk(&[&ubl, &tex_layout], "fs_tex");
        Ok(Self {
            surface,
            device,
            queue,
            config,
            color_pipe,
            tex_pipe,
            uniform,
            uniform_bind,
            tex_layout,
            sampler,
            tiles: HashMap::new(),
            vector: None,
            style: Style {
                fill: [0.1, 0.2, 0.5, 0.5], // premultiplied
                stroke: [0.1, 0.1, 0.8, 1.0],
                stroke_width: 2.0,
            },
        })
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        self.config.width = w.max(1);
        self.config.height = h.max(1);
        self.surface.configure(&self.device, &self.config);
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    pub fn has_tile(&self, t: &TileCoord) -> bool {
        self.tiles.contains_key(t)
    }

    pub fn add_tile(&mut self, t: TileCoord, bitmap: web_sys::ImageBitmap) {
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
        });
        self.queue.copy_external_image_to_texture(
            &wgpu::ImageCopyExternalImage {
                source: wgpu::ExternalImageSource::ImageBitmap(bitmap),
                origin: wgpu::Origin2d::ZERO,
                flip_y: false,
            },
            wgpu::ImageCopyTextureTagged {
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
        self.tiles.insert(t, Tile { bind, _tex: tex });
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
    pub fn render(&mut self, view: &View, grid: &TileGrid, tile_ids: &[TileCoord]) {
        let frame = match self.surface.get_current_texture() {
            Ok(f) => f,
            Err(_) => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
        };
        let (w, h) = (self.config.width as f64, self.config.height as f64);
        let m = view.clip_matrix(w, h);
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::cast_slice(&m));

        // Tile quads, one buffer per tile.
        let mut tile_draws = Vec::new();
        for t in tile_ids {
            if let Some(tile) = self.tiles.get(t) {
                let e = grid.tile_extent(*t);
                let v = |x: f64, y: f64, u: f32, vv: f32| Vertex {
                    pos: [x as f32, y as f32],
                    a: [u, vv, 0.0, 0.0],
                };
                let quad = [
                    v(e[0], e[3], 0.0, 0.0),
                    v(e[0], e[1], 0.0, 1.0),
                    v(e[2], e[3], 1.0, 0.0),
                    v(e[2], e[3], 1.0, 0.0),
                    v(e[0], e[1], 0.0, 1.0),
                    v(e[2], e[1], 1.0, 1.0),
                ];
                if let Some(b) = self.buf(&quad) {
                    tile_draws.push((b, &tile.bind));
                }
            }
        }

        // Vector buffers (stroke width tracks resolution so it stays in pixels).
        let mut fill_v = Vec::new();
        let mut stroke_v = Vec::new();
        if let Some(s) = &self.vector {
            let mk = |p: &[[f64; 2]], c: [f32; 4], out: &mut Vec<Vertex>| {
                out.extend(p.iter().map(|q| Vertex {
                    pos: [q[0] as f32, q[1] as f32],
                    a: c,
                }));
            };
            let sw = self.style.stroke_width * view.resolution();
            for poly in &s.polygons {
                // Holes unsupported in Phase 0: fill the exterior only.
                mk(&tess::triangulate(&poly[0]), self.style.fill, &mut fill_v);
                for r in poly {
                    mk(&tess::stroke_quads(r, sw), self.style.stroke, &mut stroke_v);
                }
            }
            for l in &s.lines {
                mk(&tess::stroke_quads(l, sw), self.style.stroke, &mut stroke_v);
            }
        }
        let fill_b = self.buf(&fill_v);
        let stroke_b = self.buf(&stroke_v);

        let tv = frame.texture.create_view(&Default::default());
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &tv,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.9,
                            g: 0.9,
                            b: 0.9,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.tex_pipe);
            pass.set_bind_group(0, &self.uniform_bind, &[]);
            for (b, bind) in &tile_draws {
                pass.set_bind_group(1, *bind, &[]);
                pass.set_vertex_buffer(0, b.slice(..));
                pass.draw(0..6, 0..1);
            }
            pass.set_pipeline(&self.color_pipe);
            pass.set_bind_group(0, &self.uniform_bind, &[]);
            for (b, n) in [(&fill_b, fill_v.len()), (&stroke_b, stroke_v.len())] {
                if let Some(b) = b {
                    pass.set_vertex_buffer(0, b.slice(..));
                    pass.draw(0..n as u32, 0..1);
                }
            }
        }
        self.queue.submit([enc.finish()]);
        frame.present();
    }
}
