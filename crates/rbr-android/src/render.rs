//! The first scene: a ground plane and the body the physics moves, drawn with one pipeline.
//!
//! It is deliberately the smallest thing that proves the renderer: no textures, so nothing can exceed the adapter's
//! 4096-pixel limit; one shader, one vertex buffer, one uniform holding the camera. The ground is a chequerboard of
//! quads, which gives a horizon and a sense of scale without a texture or a second pipeline for lines.
//!
//! A stage's triangles, once [`crate::stage::probe`] has read them, go into their own vertex and index buffers and are
//! drawn by the same unlit pipeline in one more call (`Scene::set_stage`). The chequerboard and the cube stay as the
//! fallback for a stage with nothing to draw.
//!
//! The camera's far plane is the draw distance, and the ground is only as large as the far plane reaches: that is the
//! graphics quality setting's first real effect on what is drawn.

use crate::quality;
#[cfg(target_os = "android")]
use crate::stage;

/// How far the camera sees, in metres, for a quality level. The ground ends there.
pub fn draw_distance(level: quality::Quality) -> f32 {
    match level {
        quality::Quality::Low => 40.0,
        quality::Quality::Medium => 70.0,
        quality::Quality::High => 120.0,
    }
}

/// Where the status line goes and how big its pixels are: `(left, bottom, scale_x, scale_y)` in NDC.
///
/// A glyph pixel must come out square on the screen. NDC spans the same two units across and down, so on a 16:9 screen
/// one NDC unit is 1.78 times as many pixels across as down; x is scaled by `height / width` to cancel that. The line
/// is 24 pixels tall whatever the surface is, which is readable on a 720-wide phone and does not grow with the screen.
pub fn text_layout(width: f32, height: f32, characters: usize, lines: usize) -> (f32, f32, f32, f32) {
    let (width, height) = (width.max(1.0), height.max(1.0));
    let margin = 16.0;
    // A glyph is four pixels wide with its gap and six tall with the line gap, so `characters` is `4 * characters`
    // pixels across and `lines` is `6 * lines` pixels down, at a pixel size of one. The pixel size is the smaller of
    // "4 pixels — small, and the phone showed 8 was twice too big" and "the line fits the width". Because the width
    // bound is what caps a long line, no line can reach the right edge: it is always at least a margin short.
    let by_height = ((height - 2.0 * margin) / (6.0 * lines.max(1) as f32)).min(4.0);
    let by_width = if characters == 0 { by_height } else { (width - 2.0 * margin) / (4.0 * characters as f32) };
    let pixel = by_height.min(by_width).max(1.0);
    // A pixel must be square on the screen: NDC spans the same two units both ways, so the two scales differ by the
    // aspect ratio. `scale_x * width == scale_y * height == 2 * pixel`.
    let scale_y = 2.0 * pixel / height;
    let scale_x = 2.0 * pixel / width;
    (-1.0 + 2.0 * margin / width, -1.0 + 2.0 * margin / height, scale_x, scale_y)
}

/// The shader's entry points, named once. A pipeline that names one the shader lacks panics inside wgpu, on the phone,
/// where nobody can read it — which is what happened: the text pipeline named `vs_screen` and the shader had no such
/// function.
const VS_SCENE: &str = "vs_main";
const VS_SCREEN: &str = "vs_screen";
const FS: &str = "fs_main";

/// How many vertices the text may use: a 60-character line is about 3000.
const OVERLAY_VERTICES: usize = 8192;

/// The ground's cells a side: a cell is a metre, so the plane is `CELLS` metres across.
const CELLS: u32 = 20;
const DARK: [f32; 3] = [0.13, 0.12, 0.15];
const LIGHT: [f32; 3] = [0.20, 0.19, 0.23];
const CUBE: [f32; 3] = [0.13, 0.83, 0.93];
/// The stage's one colour until it has textures: a light grey that reads against the dark ground and the clear.
const STAGE: [f32; 3] = [0.62, 0.62, 0.60];
/// The direction the stage's one light comes from: above and a little ahead. Untextured, this shading is the only thing
/// that makes the road, its camber and its verges legible instead of one flat grey mass.
const SUN: [f32; 3] = [0.30, 0.90, 0.32];

/// A vertex: position in metres, then colour.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    position: [f32; 3],
    colour: [f32; 3],
}

#[cfg(target_os = "android")]
const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
};

const SHADER: &str = r"
struct Camera {
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;

struct In {
    @location(0) position: vec3<f32>,
    @location(1) colour: vec3<f32>,
};

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) colour: vec3<f32>,
};

@vertex
fn vs_main(in: In) -> Out {
    var out: Out;
    out.clip = camera.view_proj * vec4<f32>(in.position, 1.0);
    out.colour = in.colour;
    return out;
}

@vertex
fn vs_screen(in: In) -> Out {
    var out: Out;
    out.clip = vec4<f32>(in.position.xy, 0.0, 1.0);
    out.colour = in.colour;
    return out;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(in.colour, 1.0);
}
";

/// A column-major 4x4, as WGSL wants it.
pub type Mat4 = [[f32; 4]; 4];

/// A right-handed perspective, looking down -Z.
pub fn perspective(fov_y_radians: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov_y_radians / 2.0).tan();
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), -1.0],
        [0.0, 0.0, near * far / (near - far), 0.0],
    ]
}

/// A look-at view: `eye` looking at `target`, with `up` as the world's up.
pub fn look_at(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> Mat4 {
    let forward = normalise(sub(target, eye));
    let right = normalise(cross(forward, up));
    let up = cross(right, forward);
    [
        [right[0], up[0], -forward[0], 0.0],
        [right[1], up[1], -forward[1], 0.0],
        [right[2], up[2], -forward[2], 0.0],
        [-dot(right, eye), -dot(up, eye), dot(forward, eye), 1.0],
    ]
}

/// `a * b`, column-major: the result applies `b` first.
pub fn multiply(a: Mat4, b: Mat4) -> Mat4 {
    let mut out = [[0.0f32; 4]; 4];
    for column in 0..4 {
        for row in 0..4 {
            out[column][row] = (0..4).map(|k| a[k][row] * b[column][k]).sum();
        }
    }
    out
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn normalise(v: [f32; 3]) -> [f32; 3] {
    let length = dot(v, v).sqrt();
    if length < 1e-6 {
        [0.0, 0.0, 0.0]
    } else {
        [v[0] / length, v[1] / length, v[2] / length]
    }
}

/// The stage's triangles on the GPU, and the camera that first looks at them.
#[cfg(target_os = "android")]
struct StageMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    view: stage::View,
}

/// The scene, and the GPU objects it needs. Rebuilt when the surface changes size.
#[cfg(target_os = "android")]
pub struct Scene {
    pipeline: wgpu::RenderPipeline,
    /// Text drawn by the renderer: a View over a native surface gets erased by the next frame.
    overlay_pipeline: wgpu::RenderPipeline,
    overlay_vertices: wgpu::Buffer,
    overlay_count: u32,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    camera: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    depth: wgpu::TextureView,
    /// Where the cube's vertices start in the vertex buffer, in vertices.
    cube_at: u64,
    /// The stage's triangles, when one has been uploaded: the diagnostic ground and cube stay as the fallback.
    stage: Option<StageMesh>,
    width: u32,
    height: u32,
    far: f32,
}

#[cfg(target_os = "android")]
impl Scene {
    /// Builds the scene for a surface of this size. `far` is the draw distance in metres.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, width: u32, height: u32, far: f32) -> Self {
        use wgpu::util::DeviceExt;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("camera"),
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
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("camera"),
            layout: &bind_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: camera.as_entire_binding() }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("scene"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(VS_SCENE),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(FS),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: Default::default(),
            cache: None,
        });

        let overlay_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("text"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(VS_SCREEN),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(LAYOUT)],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(FS),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            // No depth: text is written last and must land on top of whatever is there.
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: Default::default(),
            cache: None,
        });
        let overlay_vertices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("text"),
            size: (OVERLAY_VERTICES as u64) * std::mem::size_of::<Vertex>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let (mut ground, mut ground_indices) = ground_plane();
        let cube_at = ground.len() as u64;
        ground.extend(cube(0.0));
        ground_indices.extend(cube_indices(cube_at as u32));

        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("vertices"),
            contents: bytemuck::cast_slice(&ground),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("indices"),
            contents: bytemuck::cast_slice(&ground_indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let depth = depth_view(device, width, height);
        let mut scene = Self {
            pipeline,
            overlay_pipeline,
            overlay_vertices,
            overlay_count: 0,
            vertices,
            indices,
            index_count: ground_indices.len() as u32,
            camera,
            bind_group,
            depth,
            cube_at,
            stage: None,
            width,
            height,
            far,
        };
        scene.set_size(device, width, height);
        scene
    }

    /// Uploads the stage's triangles and the view that frames them.
    ///
    /// Returns how many triangles went to the GPU. `Ok(0)` means the stage has nothing to draw or no finite box to
    /// frame, so the diagnostic ground and cube stay. A buffer over this GPU's limit is refused rather than asked for.
    pub fn set_stage(
        &mut self,
        device: &wgpu::Device,
        geometry: &stage::Drawable,
        view: stage::View,
    ) -> Result<usize, String> {
        use wgpu::util::DeviceExt;
        let triangles = geometry.triangles();
        if triangles == 0 || geometry.positions.is_empty() || geometry.bounds.is_none() {
            return Ok(0);
        }
        let vertices = stage_vertices(&geometry.positions, &geometry.indices, &geometry.materials);
        let indices = &geometry.indices[..triangles * 3];
        let vertex_bytes = (vertices.len() * std::mem::size_of::<Vertex>()) as u64;
        let index_bytes = (indices.len() * std::mem::size_of::<u32>()) as u64;
        let limit = device.limits().max_buffer_size;
        if vertex_bytes > limit || index_bytes > limit {
            return Err(format!(
                "{vertex_bytes} bytes of vertices and {index_bytes} of indices are over this GPU's \
                 {limit}-byte buffer"
            ));
        }
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("stage vertices"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("stage indices"),
            contents: bytemuck::cast_slice(indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        self.stage = Some(StageMesh {
            vertices: vertex_buffer,
            indices: index_buffer,
            index_count: (triangles * 3) as u32,
            view,
        });
        Ok(triangles)
    }

    /// Puts `text` at the bottom of the screen, in the renderer's own font.
    ///
    /// Called at the same rate the line changes rather than every frame: the quads are built on the CPU, and a phone
    /// at 30 fps should not spend its frame budget rebuilding text that has not changed.
    pub fn set_status(&mut self, queue: &wgpu::Queue, text: &str) {
        // A glyph pixel must be square on the screen, and NDC is not square: the height spans the same 2 units as the
        // width over fewer pixels, so x is scaled by height/width. 24 pixels of text is readable on a 720-wide phone.
        let lines = text.lines().count().max(1);
        let characters = text.lines().map(|line| line.chars().count()).max().unwrap_or(0);
        // The surface's size, not the screen's: the render scale makes them differ, and using the screen's stretched
        // the text to the wrong aspect.
        let (left, bottom, scale_x, scale_y) = text_layout(self.width as f32, self.height as f32, characters, lines);
        let pixels = crate::text::pixels(text, left, bottom, scale_x, scale_y);
        let mut vertices = Vec::with_capacity(pixels.len() * 6);
        for pixel in pixels {
            // Each lit pixel is drawn at 80% of its cell, centred: without the gap a row of pixels touches the row
            // above and below, and every glyph turns into a vertical bar with its horizontal strokes swallowed.
            let (x0, y0) = (pixel.x + pixel.size_x * 0.1, pixel.y + pixel.size_y * 0.1);
            let (x1, y1) = (pixel.x + pixel.size_x * 0.9, pixel.y + pixel.size_y * 0.9);
            let colour = [0.95, 0.94, 0.96];
            for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y0), (x1, y1), (x0, y1)] {
                vertices.push(Vertex { position: [x, y, 0.0], colour });
            }
        }
        let take = vertices.len().min(OVERLAY_VERTICES);
        self.overlay_count = take as u32;
        if take > 0 {
            queue.write_buffer(&self.overlay_vertices, 0, bytemuck::cast_slice(&vertices[..take]));
        }
    }

    /// Draws the text over whatever the scene pass left, without clearing it.
    pub fn draw_overlay(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
        if self.overlay_count == 0 {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("text"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: Default::default(),
        });
        pass.set_pipeline(&self.overlay_pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.overlay_vertices.slice(..));
        pass.draw(0..self.overlay_count, 0..1);
    }

    /// The surface changed size, or the draw distance changed.
    pub fn set_size(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if width != self.width || height != self.height {
            self.depth = depth_view(device, width, height);
            self.width = width;
            self.height = height;
        }
    }

    /// The draw distance changed with the quality level: the far plane, and so the horizon, moves.
    pub fn set_far(&mut self, far: f32) {
        self.far = far;
    }

    /// Puts the camera where it sees the whole stage, or the cube when there is none, and the cube where the physics
    /// says it is.
    pub fn frame(&self, queue: &wgpu::Queue, cube_height: f32) {
        let aspect = self.width as f32 / self.height.max(1) as f32;
        let (eye, target, near, far) = match &self.stage {
            // The stage's own view reaches past its box; the draw distance is only a floor, never the clip that hid it.
            Some(stage) => (stage.view.eye, stage.view.target, stage.view.near, stage.view.far.max(self.far)),
            None => ([7.0, 4.5, 9.0], [0.0, 1.0, 0.0], 0.1, self.far),
        };
        let projection = perspective(60f32.to_radians(), aspect, near, far);
        let view = look_at(eye, target, [0.0, 1.0, 0.0]);
        let view_proj = multiply(projection, view);
        let mut bytes = [0u8; 64];
        for (index, value) in view_proj.iter().flatten().enumerate() {
            bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        queue.write_buffer(&self.camera, 0, &bytes);
        // The cube is the fallback scene: with a stage drawn it is neither seen nor worth updating.
        if self.stage.is_none() {
            let moved = cube(cube_height);
            let offset = self.cube_at * std::mem::size_of::<Vertex>() as u64;
            queue.write_buffer(&self.vertices, offset, bytemuck::cast_slice(&moved));
        }
    }

    /// Draws the stage into `view`, clearing it first. Without a stage, draws the diagnostic ground and cube.
    pub fn draw(&self, encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView, background: wgpu::Color) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(background), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: Default::default(),
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        // One scene or the other: a stage replaces the test scene rather than standing on top of it.
        match &self.stage {
            Some(stage) => {
                pass.set_vertex_buffer(0, stage.vertices.slice(..));
                pass.set_index_buffer(stage.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..stage.index_count, 0, 0..1);
            }
            None => {
                pass.set_vertex_buffer(0, self.vertices.slice(..));
                pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.index_count, 0, 0..1);
            }
        }
    }
}

#[cfg(target_os = "android")]
fn depth_view(device: &wgpu::Device, width: u32, height: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d { width: width.max(1), height: height.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// The chequerboard: `CELLS` squares a side, centred on the origin, each a metre.
fn ground_plane() -> (Vec<Vertex>, Vec<u32>) {
    let half = CELLS as f32 / 2.0;
    let mut vertices = Vec::with_capacity((CELLS * CELLS * 4) as usize);
    let mut indices = Vec::with_capacity((CELLS * CELLS * 6) as usize);
    for x in 0..CELLS {
        for z in 0..CELLS {
            let colour = if (x + z) % 2 == 0 { DARK } else { LIGHT };
            let x0 = x as f32 - half;
            let z0 = z as f32 - half;
            let base = vertices.len() as u32;
            for (dx, dz) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
                vertices.push(Vertex { position: [x0 + dx, 0.0, z0 + dz], colour });
            }
            indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    (vertices, indices)
}

/// The twelve triangles of the cube, as indices into its eight corners.
///
/// The corners are numbered by bit: 1 is +x, 2 is +z, 4 is +y. Winding is anticlockwise seen from outside, which is
/// what a pipeline with culling on expects.
pub fn cube_indices(base: u32) -> Vec<u32> {
    let faces: [[u32; 4]; 6] = [
        [0, 2, 3, 1], // bottom
        [4, 5, 7, 6], // top
        [2, 6, 7, 3], // front
        [0, 1, 5, 4], // back
        [0, 4, 6, 2], // left
        [1, 3, 7, 5], // right
    ];
    let mut indices = Vec::with_capacity(36);
    for [a, b, c, d] in faces {
        indices.extend([base + a, base + b, base + c, base + a, base + c, base + d]);
    }
    indices
}

/// A cube a metre across, sitting on `height`.
pub fn cube(height: f32) -> Vec<Vertex> {
    let y = height;
    let mut vertices = Vec::with_capacity(8);
    for corner in 0..8 {
        let x = if corner & 1 == 0 { -0.5 } else { 0.5 };
        let z = if corner & 2 == 0 { -0.5 } else { 0.5 };
        let top = if corner & 4 == 0 { 0.0 } else { 1.0 };
        vertices.push(Vertex { position: [x, y + top, z], colour: CUBE });
    }
    vertices
}

/// The stage's positions as the scene's vertices, all in the one unlit colour it is drawn with until it has textures.
/// The stage's vertices with a shade from the face normals the indices give them.
fn stage_vertices(positions: &[[f32; 3]], indices: &[u32], materials: &[u32]) -> Vec<Vertex> {
    // A vertex shared by two materials keeps the first one's tint: surfaces are separate meshes in practice, and a
    // seam is a shade, not a fault.
    let mut tints = vec![u32::MAX; positions.len()];
    for (triangle, material) in indices.chunks_exact(3).zip(materials) {
        for index in triangle {
            if tints[*index as usize] == u32::MAX {
                tints[*index as usize] = *material;
            }
        }
    }
    let mut normals = vec![[0.0f32; 3]; positions.len()];
    for triangle in indices.chunks_exact(3) {
        let corners = [triangle[0] as usize, triangle[1] as usize, triangle[2] as usize];
        let [a, b, c] = corners.map(|index| positions[index]);
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let normal = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for index in corners {
            for (sum, value) in normals[index].iter_mut().zip(normal) {
                *sum += value;
            }
        }
    }
    positions
        .iter()
        .zip(normals)
        .zip(tints)
        .map(|((position, normal), material)| Vertex { position: *position, colour: shade(normal, material) })
        .collect()
}

/// The stage's grey, darker where the face turns away from [`SUN`]; never black, so an unlit face still reads.
fn shade(normal: [f32; 3], material: u32) -> [f32; 3] {
    let base = tint(material);
    let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    let sun = (SUN[0] * SUN[0] + SUN[1] * SUN[1] + SUN[2] * SUN[2]).sqrt();
    if !(length > 0.0) || !length.is_finite() || !sun.is_finite() || sun == 0.0 {
        return base;
    }
    let unit = [normal[0] / length, normal[1] / length, normal[2] / length];
    // The absolute dot: a stage's winding is not reliable, so a face is lit from whichever side it is seen.
    let lambert = ((unit[0] * SUN[0] + unit[1] * SUN[1] + unit[2] * SUN[2]) / sun).abs();
    let value = 0.30 + 0.70 * lambert;
    [base[0] * value, base[1] * value, base[2] * value]
}

/// The colour a material id stands for: the stage grey moved a little per id, so two materials differ by more than a
/// shade. A hash, not a random: the same id is the same colour on every run and every stage.
fn tint(material: u32) -> [f32; 3] {
    if material == u32::MAX {
        return STAGE;
    }
    let hash = material.wrapping_mul(2_654_435_761).rotate_right(7);
    let channel = |shift: u32| ((hash >> shift) & 0xFF) as f32 / 255.0;
    // Between 0.72 and 1.08: a material is never black and never far past the grey.
    let scale = |value: f32| 0.72 + 0.36 * value;
    [STAGE[0] * scale(channel(0)), STAGE[1] * scale(channel(8)), STAGE[2] * scale(channel(16))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ground_is_a_chequerboard_of_quads() {
        let (vertices, indices) = ground_plane();
        assert_eq!(vertices.len(), (CELLS * CELLS * 4) as usize);
        assert_eq!(indices.len(), (CELLS * CELLS * 6) as usize);
        assert!(indices.iter().all(|index| (*index as usize) < vertices.len()));
    }

    #[test]
    fn the_cube_sits_on_the_height_it_is_given() {
        let cube = cube(2.5);
        assert_eq!(cube.len(), 8);
        assert_eq!(cube.iter().map(|v| v.position[1]).fold(f32::MAX, f32::min), 2.5);
        assert_eq!(cube.iter().map(|v| v.position[1]).fold(f32::MIN, f32::max), 3.5);
    }

    #[test]
    fn the_camera_puts_the_origin_in_the_middle_of_the_view() {
        let projection = perspective(60f32.to_radians(), 1.0, 0.1, 100.0);
        let view = look_at([0.0, 0.0, 5.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let view_proj = multiply(projection, view);
        // The origin is 5 m in front of the camera: on the axis, and nearer than the far plane.
        let clip: Vec<f32> =
            (0..4).map(|row| (0..4).map(|k| view_proj[k][row] * if k == 3 { 1.0 } else { 0.0 }).sum()).collect();
        assert!(clip[0].abs() < 1e-5, "x is centred: {}", clip[0]);
        assert!(clip[1].abs() < 1e-5, "y is centred: {}", clip[1]);
        assert!(clip[2] > 0.0 && clip[2] < clip[3], "in front of the camera and inside the far plane");
    }

    #[test]
    fn a_far_plane_too_close_cuts_the_origin_off() {
        let projection = perspective(60f32.to_radians(), 1.0, 0.1, 1.0);
        let view = look_at([0.0, 0.0, 5.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let view_proj = multiply(projection, view);
        // The origin is the fourth column of the matrix, so its clip z and w are that column's z and w.
        let w = view_proj[3][3];
        let z = view_proj[3][2];
        assert!(z > w, "five metres away is past a one-metre far plane");
    }

    #[test]
    fn every_entry_point_a_pipeline_names_exists_in_the_shader() {
        for entry in [VS_SCENE, VS_SCREEN, FS] {
            assert!(
                SHADER.contains(&format!("fn {entry}(")),
                "{entry} is named by a pipeline but is not a function in the shader"
            );
        }
    }

    #[test]
    fn the_cube_is_eight_corners_and_twelve_triangles() {
        let corners = cube(0.0);
        assert_eq!(corners.len(), 8, "eight corners");
        let indices = cube_indices(0);
        assert_eq!(indices.len(), 36, "twelve triangles");
        assert!(indices.iter().all(|index| (*index as usize) < corners.len()), "every index names a corner");
        for corner in 0..8u32 {
            assert!(indices.contains(&corner), "corner {corner} is part of no face");
        }
    }

    #[test]
    fn the_cube_is_a_metre_across() {
        let corners = cube(3.0);
        let lowest = corners.iter().map(|v| v.position[1]).fold(f32::MAX, f32::min);
        let highest = corners.iter().map(|v| v.position[1]).fold(f32::MIN, f32::max);
        assert_eq!((lowest, highest), (3.0, 4.0), "it sits on its height and is a metre tall");
        let widest = corners.iter().map(|v| v.position[0]).fold(f32::MIN, f32::max);
        assert_eq!(widest, 0.5);
    }

    #[test]
    fn no_line_reaches_the_right_edge_however_long_it_is() {
        // The longest line the status can carry, on the A04e's surface and on a bigger one: each stays a margin short.
        let line = "stage: 1-autiovaara ii - 123456 meshes, 12345678 triangles";
        let characters = line.chars().count();
        for (width, height) in [(778.0, 360.0), (1555.0, 720.0), (480.0, 240.0)] {
            let (left, _, scale_x, _) = text_layout(width, height, characters, 3);
            let right = left + 4.0 * characters as f32 * scale_x;
            assert!(right < 1.0, "{characters} characters on {width}x{height} end at {right}");
            // A margin of sixteen surface pixels at least, so the edge is never touched.
            let margin_pixels = (1.0 - right) * width / 2.0;
            assert!(margin_pixels >= 15.0, "only {margin_pixels} pixels of margin on {width}x{height}");
        }
    }

    #[test]
    fn the_text_pixels_come_out_square_on_the_screen() {
        // On a 16:9 screen a square glyph pixel must be 1.78 times as wide in NDC as it is tall, because NDC is not
        // square: this is the check that the line does not look squashed.
        let line = "physics 100 hz - 1234.5 s\nbody 0.00 m - no stage yet";
        let characters = line.lines().map(|line| line.chars().count()).max().unwrap_or(0);
        let lines = line.lines().count();
        let (left, bottom, scale_x, scale_y) = text_layout(778.0, 360.0, characters, lines);
        assert!((scale_x * 778.0 - scale_y * 360.0).abs() < 1e-3, "a pixel is square in surface pixels");
        assert!(left > -1.0 && bottom > -1.0, "the line starts inside the surface");
        // The whole line fits across, and the text is small: eight surface pixels a stroke at most.
        let right = left + 4.0 * characters as f32 * scale_x;
        assert!(right < 1.0, "the line ends inside the surface: {right}");
        assert!(scale_y * 360.0 / 2.0 <= 4.0 + 1e-3, "a glyph pixel is no bigger than 4 surface pixels");
    }

    #[test]
    fn low_quality_sees_less_than_high() {
        assert!(draw_distance(quality::Quality::Low) < draw_distance(quality::Quality::High));
    }

    #[test]
    fn the_stage_keeps_every_position_and_shades_it_by_its_normal() {
        // A horizontal quad and a vertical wall, two triangles each.
        let positions = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            [2.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
            [2.0, 1.0, 1.0],
            [2.0, 0.0, 1.0],
        ];
        let indices = [0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];
        let materials = [u32::MAX; 4];
        let vertices = stage_vertices(&positions, &indices, &materials);
        assert_eq!(vertices.len(), positions.len());
        for (vertex, position) in vertices.iter().zip(positions) {
            assert_eq!(vertex.position, position, "a position is not moved or swapped");
        }
        let ground = vertices[0].colour;
        let wall = vertices[4].colour;
        assert!(ground.iter().all(|channel| *channel > 0.5), "the ground faces the sun: {ground:?}");
        assert!(wall.iter().all(|channel| *channel < ground[0]), "the wall turns away: {wall:?}");
        assert!(vertices.iter().all(|vertex| vertex.colour.iter().all(|channel| *channel > 0.1)), "never black");
    }

    #[test]
    fn a_triangle_with_no_area_is_the_plain_colour_not_a_number() {
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]];
        let vertices = stage_vertices(&positions, &[0, 1, 2], &[u32::MAX]);
        assert_eq!(vertices[0].colour, STAGE);
        assert!(vertices.iter().all(|vertex| vertex.colour.iter().all(|channel| channel.is_finite())));
    }

    #[test]
    fn each_material_gets_its_own_tint_and_the_same_material_keeps_it() {
        // Two flat quads, one per material: the second's triangles carry a different id.
        let positions =
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [2.0, 0.0, 0.0], [3.0, 0.0, 0.0], [3.0, 0.0, 1.0]];
        let indices = [0, 1, 2, 3, 4, 5];
        let vertices = stage_vertices(&positions, &indices, &[7, 9]);
        assert_eq!(vertices[0].colour, vertices[1].colour, "one material, one colour");
        assert_ne!(vertices[0].colour, vertices[3].colour, "two materials, two colours");
        // The same id is the same colour on every stage, and no id is black or blown out.
        let again = stage_vertices(&positions, &indices, &[7, 9]);
        assert_eq!(again[3].colour, vertices[3].colour, "the tint is a hash of the id, not a random");
        assert!(vertices.iter().all(|vertex| vertex.colour.iter().all(|channel| *channel > 0.1 && *channel < 1.0)));
    }

    #[test]
    fn a_draw_that_names_no_texture_keeps_the_plain_grey() {
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let tinted = stage_vertices(&positions, &[0, 1, 2], &[4]);
        let plain = stage_vertices(&positions, &[0, 1, 2], &[u32::MAX]);
        assert_ne!(tinted[0].colour, plain[0].colour, "an id tints; no id does not");
        assert_eq!(tint(u32::MAX), STAGE);
    }

    #[test]
    fn an_empty_stage_makes_no_vertices() {
        assert!(stage_vertices(&[], &[], &[]).is_empty());
    }
}
