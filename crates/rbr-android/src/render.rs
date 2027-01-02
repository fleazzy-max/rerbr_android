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
/// The sky dome's colours: deep at the zenith, pale at the horizon.
pub const SKY_ZENITH: [f32; 3] = [0.20, 0.38, 0.62];
pub const SKY_HORIZON: [f32; 3] = [0.72, 0.78, 0.85];

/// A hemisphere of `radius` around the origin, `segments` around and `rings` up, its vertices coloured by elevation.
///
/// Drawn without writing depth, first in the pass, it fills whatever the stage's geometry does not cover: the red clear
/// colour was the sky before this, and stays the sky if the dome cannot be built.
/// Two triangles covering the whole screen, coloured from the zenith at the top to the horizon at the bottom.
///
/// The dome is geometry, and geometry can leave gaps: the emulator showed a band of the clear colour between the
/// ground's edge and the sky, and the clear colour is the touch diagnostic, so the band was bright red. This fills
/// every pixel first, so whatever the geometry does, the background is sky.
pub(crate) fn background() -> Vec<Vertex> {
    let mut vertices = Vec::with_capacity(6);
    for (x, y, colour) in [
        (-1.0, 1.0, SKY_ZENITH),
        (1.0, 1.0, SKY_ZENITH),
        (1.0, -1.0, SKY_HORIZON),
        (-1.0, 1.0, SKY_ZENITH),
        (1.0, -1.0, SKY_HORIZON),
        (-1.0, -1.0, SKY_HORIZON),
    ] {
        vertices.push(Vertex { position: [x, y, 0.0], colour, uv: [0.0, 0.0] });
    }
    vertices
}

pub(crate) fn dome(radius: f32, segments: usize, rings: usize) -> (Vec<Vertex>, Vec<u32>) {
    let mut vertices = Vec::with_capacity((segments + 1) * (rings + 1));
    // The rings start below the horizon: a dome that ends exactly at it leaves a band of the clear colour showing
    // between the sky's rim and the ground as soon as the camera looks down, which is what the emulator's screenshot
    // showed on the first run.
    let below = -SKY_BELOW_HORIZON * std::f32::consts::FRAC_PI_2;
    for ring in 0..=rings {
        // 0 at the horizon, 1 at the zenith; below the horizon the horizon colour carries on down.
        let elevation = ring as f32 / rings as f32;
        let angle = below + elevation * (std::f32::consts::FRAC_PI_2 - below);
        let (sin, cos) = angle.sin_cos();
        let shade = (angle / std::f32::consts::FRAC_PI_2).clamp(0.0, 1.0);
        let colour = [
            SKY_HORIZON[0] + (SKY_ZENITH[0] - SKY_HORIZON[0]) * shade,
            SKY_HORIZON[1] + (SKY_ZENITH[1] - SKY_HORIZON[1]) * shade,
            SKY_HORIZON[2] + (SKY_ZENITH[2] - SKY_HORIZON[2]) * shade,
        ];
        for segment in 0..=segments {
            let turn = segment as f32 / segments as f32 * std::f32::consts::TAU;
            vertices.push(Vertex {
                position: [cos * turn.cos() * radius, sin * radius, cos * turn.sin() * radius],
                colour,
                uv: [0.0, 0.0],
            });
        }
    }
    let stride = segments + 1;
    let mut indices = Vec::with_capacity(segments * rings * 6);
    for ring in 0..rings {
        for segment in 0..segments {
            let (a, b) = (ring * stride + segment, ring * stride + segment + 1);
            let (c, d) = ((ring + 1) * stride + segment, (ring + 1) * stride + segment + 1);
            indices.extend_from_slice(&[a as u32, c as u32, b as u32, b as u32, c as u32, d as u32]);
        }
    }
    (vertices, indices)
}

/// The dome sits just inside the far plane, so it is never clipped by it.
const SKY_RADIUS: f32 = 0.9;
const SKY_SEGMENTS: usize = 24;
const SKY_RINGS: usize = 16;
/// How far below the horizon the dome reaches, as a fraction of a right angle: 1.0 is the nadir. A dome that stops
/// short leaves the clear colour visible in the gap between its rim and the edge of the ground, which is what the
/// emulator's screenshot showed both at 0 and at 0.25; a full sphere cannot leave a gap at all.
const SKY_BELOW_HORIZON: f32 = 1.0;

#[cfg(target_os = "android")]
fn sky_buffers(device: &wgpu::Device, far: f32) -> (wgpu::Buffer, wgpu::Buffer) {
    use wgpu::util::DeviceExt;
    let (vertices, indices) = dome(far * SKY_RADIUS, SKY_SEGMENTS, SKY_RINGS);
    (
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sky vertices"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        }),
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sky indices"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        }),
    )
}

pub fn draw_distance(level: quality::Quality) -> f32 {
    match level {
        // 40 m left the buildings out of the picture on the A04e while the frame stayed at 30 fps, so low starts at
        // the medium distance: the far plane clips fragments, not submissions, and the cost of the change is what
        // `submitted` in the fps line now reports.
        quality::Quality::Low => 100.0,
        quality::Quality::Medium => 140.0,
        quality::Quality::High => 240.0,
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
pub(crate) struct Vertex {
    position: [f32; 3],
    colour: [f32; 3],
    uv: [f32; 2],
}

#[cfg(target_os = "android")]
const LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
};

const SHADER: &str = r"
struct Camera {
    view_proj: mat4x4<f32>,
    /// What the pass is drawing: the stage as it is, the car where it has been driven to.
    model: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;

// The material's texture, or a white texel when it has none: the vertex colour then shows through unchanged.
@group(1) @binding(0) var material_texture: texture_2d<f32>;
@group(1) @binding(1) var material_sampler: sampler;

struct In {
    @location(0) position: vec3<f32>,
    @location(1) colour: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) colour: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

@vertex
fn vs_main(in: In) -> Out {
    var out: Out;
    out.clip = camera.view_proj * camera.model * vec4<f32>(in.position, 1.0);
    out.colour = in.colour;
    out.uv = in.uv;
    return out;
}

@vertex
fn vs_screen(in: In) -> Out {
    var out: Out;
    out.clip = vec4<f32>(in.position.xy, 0.0, 1.0);
    out.colour = in.colour;
    out.uv = in.uv;
    return out;
}

@fragment
fn fs_main(in: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(in.colour * textureSample(material_texture, material_sampler, in.uv).rgb, 1.0);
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

/// The car's buffers: one mesh, drawn with its own uniform and the white texel until its pictures are read.
#[cfg(target_os = "android")]
struct CarMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    /// One per material run in the index buffer: its picture's bind group and the range to draw.
    batches: Vec<Batch>,
}

/// The 128 bytes a camera uniform holds: the view and the model, column-major.
#[cfg(target_os = "android")]
fn uniforms(view_proj: Mat4, model: Mat4) -> [u8; 128] {
    let mut bytes = [0u8; 128];
    for (index, value) in view_proj.iter().chain(model.iter()).flatten().enumerate() {
        bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes
}

/// The matrix that changes nothing: what the stage is drawn with, and the car until it moves.
pub fn identity() -> Mat4 {
    [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]
}

/// A translation and a yaw about y, for a car's pose in stage space.
///
/// The car model's nose is its -z (`coords::car_to_stage`), so at yaw 0 the nose points along the stage's -z and a
/// positive yaw turns it towards +x — the same convention as `drive::Car::forward`, which
/// `a_pose_turns_the_nose_the_way_driving_turns_it` holds this to.
pub fn pose(position: [f32; 3], yaw: f32) -> Mat4 {
    let (sin, cos) = yaw.sin_cos();
    [[cos, 0.0, sin, 0.0], [0.0, 1.0, 0.0, 0.0], [-sin, 0.0, cos, 0.0], [position[0], position[1], position[2], 1.0]]
}

/// The car's pose on a surface: its nose along `yaw` projected onto the surface, its up along `normal`.
///
/// The car's model has its nose along -z and its up along +y, so the columns are the model's x, y and z axes in the
/// stage's space. A normal of `[0, 1, 0]` gives exactly [`pose`], which is what flat ground is.
#[allow(clippy::neg_cmp_op_on_partial_ord)] // `!(x > 0.0)` is the NaN guard, and it reads as one
pub fn pose_on(position: [f32; 3], yaw: f32, normal: [f32; 3]) -> Mat4 {
    let (sin, cos) = yaw.sin_cos();
    let forward = [sin, 0.0, -cos];
    let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    if !(length > 0.0) || !length.is_finite() {
        return pose(position, yaw);
    }
    let up = [normal[0] / length, normal[1] / length, normal[2] / length];
    // The heading, laid onto the surface: on a slope the car points along the road, not into it.
    let along = dot(forward, up);
    let mut ahead = [forward[0] - up[0] * along, forward[1] - up[1] * along, forward[2] - up[2] * along];
    let flat = (ahead[0] * ahead[0] + ahead[1] * ahead[1] + ahead[2] * ahead[2]).sqrt();
    if !(flat > 1e-4) {
        // A surface standing on end has no heading on it: fall back to the flat pose rather than a singular one.
        return pose(position, yaw);
    }
    for value in &mut ahead {
        *value /= flat;
    }
    let back = [-ahead[0], -ahead[1], -ahead[2]];
    let right = cross(up, back);
    [
        [right[0], right[1], right[2], 0.0],
        [up[0], up[1], up[2], 0.0],
        [back[0], back[1], back[2], 0.0],
        [position[0], position[1], position[2], 1.0],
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
    /// One per material run in the index buffer: its texture's bind group and the range to draw.
    batches: Vec<Batch>,
}

/// A run of triangles that share a material, and the bind group its texture is in.
#[cfg(target_os = "android")]
struct Batch {
    group: wgpu::BindGroup,
    first: u32,
    count: u32,
}

/// The scene, and the GPU objects it needs. Rebuilt when the surface changes size.
#[cfg(target_os = "android")]
pub struct Scene {
    pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    background_pipeline: wgpu::RenderPipeline,
    background_vertices: wgpu::Buffer,
    sky_vertices: wgpu::Buffer,
    sky_indices: wgpu::Buffer,
    sky_count: u32,
    /// Text drawn by the renderer: a View over a native surface gets erased by the next frame.
    overlay_pipeline: wgpu::RenderPipeline,
    overlay_vertices: wgpu::Buffer,
    overlay_count: u32,
    control_count: u32,
    text_count: u32,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    camera: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// The car's own camera uniform: the same view with the car's pose in `model`.
    car_camera: wgpu::Buffer,
    car_group: wgpu::BindGroup,
    material_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// A white 1×1 texture: a material with no texture keeps its vertex tint, and so do the cube, the ground and the text.
    white: wgpu::BindGroup,
    /// Why the textured pipeline could not be built, when it could not: the stage is then drawn untextured.
    texture_error: Option<String>,
    depth: wgpu::TextureView,
    /// The triangles the last `draw` submitted: the number to watch when the draw distance changes, because the far
    /// plane does not reduce it — only culling would.
    submitted: std::cell::Cell<u32>,
    /// Where the cube's vertices start in the vertex buffer, in vertices.
    cube_at: u64,
    /// The stage's triangles, when one has been uploaded: the diagnostic ground and cube stay as the fallback.
    stage: Option<StageMesh>,
    /// The car's triangles, in its own model space, and where it is.
    car: Option<CarMesh>,
    /// Where the frame is looked at from while a car is driven, over the stage's own fit.
    chase: std::cell::Cell<Option<stage::View>>,
    /// Where the car stands: its model matrix, written into the car's uniform every frame.
    car_model: std::cell::Cell<Mat4>,
    width: u32,
    height: u32,
    far: f32,
}

#[cfg(target_os = "android")]
impl Scene {
    /// Builds the scene for a surface of this size. `far` is the draw distance in metres.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        far: f32,
    ) -> Self {
        use wgpu::util::DeviceExt;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("scene"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camera"),
            size: 128,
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
        // The car is the one mesh that moves, so it gets its own copy of the same uniform: `frame` puts its pose in it.
        let car_camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("car camera"),
            size: 128,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let car_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("car camera"),
            layout: &bind_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: car_camera.as_entire_binding() }],
        });
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("material"),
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("material"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let white = white_group(device, queue, &material_layout, &sampler);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene"),
            bind_group_layouts: &[Some(&bind_layout), Some(&material_layout)],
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

        // The sky: the same shader and the white texel, drawn first and never writing depth, so any geometry covers it.
        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky"),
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
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: Default::default(),
            cache: None,
        });
        let (sky_vertices, sky_indices) = sky_buffers(device, far);
        let background_vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sky background"),
            contents: bytemuck::cast_slice(&background()),
            usage: wgpu::BufferUsages::VERTEX,
        });
        // Screen space, no depth: drawn first, under everything, and unable to leave a pixel untouched.
        let background_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky background"),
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
            // The scene pass has a depth attachment, and a pipeline without one cannot be used in it — that
            // mismatch panicked on the emulator. `Always` and no write: the background never hides anything.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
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
            sky_pipeline,
            background_pipeline,
            background_vertices,
            sky_vertices,
            sky_indices,
            sky_count: (crate::render::dome(far * SKY_RADIUS, SKY_SEGMENTS, SKY_RINGS).1).len() as u32,
            overlay_pipeline,
            overlay_vertices,
            overlay_count: 0,
            control_count: 0,
            text_count: 0,
            vertices,
            indices,
            index_count: ground_indices.len() as u32,
            camera,
            bind_group,
            material_layout,
            sampler,
            white,
            texture_error: None,
            depth,
            cube_at,
            stage: None,
            car: None,
            chase: std::cell::Cell::new(None),
            car_model: std::cell::Cell::new(identity()),
            car_camera,
            car_group,
            submitted: std::cell::Cell::new(0),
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
        queue: &wgpu::Queue,
        geometry: &stage::Drawable,
        textures: &crate::textures::Loaded,
        view: stage::View,
    ) -> Result<usize, String> {
        use wgpu::util::DeviceExt;
        let triangles = geometry.triangles();
        if triangles == 0 || geometry.positions.is_empty() || geometry.bounds.is_none() {
            return Ok(0);
        }
        let vertices = stage_vertices(&geometry.positions, &geometry.uvs, &geometry.indices, &geometry.materials);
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
        let batches = self.batches(device, queue, &geometry.materials, &textures.textures);
        self.stage = Some(StageMesh {
            vertices: vertex_buffer,
            indices: index_buffer,
            index_count: (triangles * 3) as u32,
            view,
            batches,
        });
        Ok(triangles)
    }

    /// Whether the car is on the scene: a rebuilt scene holds nothing until it is uploaded again.
    pub fn has_car(&self) -> bool {
        self.car.is_some()
    }

    /// The material runs of the index buffer, each with the bind group of its texture.
    ///
    /// A material whose texture is missing or could not be uploaded gets the white texel, so its vertices keep their
    /// tint: one bad texture costs that material's picture, never the stage.
    fn batches(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        materials: &[u32],
        textures: &std::collections::HashMap<u32, crate::textures::Texture>,
    ) -> Vec<Batch> {
        runs(materials, |material| textures.contains_key(&material))
            .into_iter()
            .map(|(key, first, count)| {
                let group = key
                    .and_then(|material| textures.get(&material))
                    .and_then(|texture| material_group(device, queue, &self.material_layout, &self.sampler, texture))
                    .unwrap_or_else(|| self.white.clone());
                Batch { group, first, count }
            })
            .collect()
    }

    /// Puts the driving controls on the screen: the steering strip and its knob, the pedals, the handbrake and the
    /// restart box, each lit while it is held.
    ///
    /// Opaque, because the text pipeline replaces the pixel rather than blending with it: a dark control reads on the
    /// road, and a bright one reads on the dark.
    pub fn set_controls(
        &mut self,
        queue: &wgpu::Queue,
        layout: &crate::touch::Layout,
        controls: &crate::touch::Controls,
    ) {
        const DIM: [f32; 3] = [0.20, 0.19, 0.23];
        const HELD: [f32; 3] = [0.95, 0.74, 0.22];
        const KNOB: [f32; 3] = [0.62, 0.61, 0.66];
        // A box in screen fractions from the top left, in the overlay space: x -1..1 left to right, y 1..-1 top to
        // bottom.
        fn quad(out: &mut Vec<Vertex>, [x, y, w, h]: [f32; 4], colour: [f32; 3]) {
            let (x0, x1) = (-1.0 + 2.0 * x, -1.0 + 2.0 * (x + w));
            let (y0, y1) = (1.0 - 2.0 * y, 1.0 - 2.0 * (y + h));
            for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y0), (x1, y1), (x0, y1)] {
                out.push(Vertex { position: [x, y, 0.0], colour, uv: [0.0, 0.0] });
            }
        }
        let mut vertices = Vec::with_capacity(256);
        // The whole left edge steers, so the bar says where the thumb may go and the knob says where the wheel is.
        let strip = [0.02, 0.86, (layout.steering - 0.04).max(0.02), 0.10];
        quad(&mut vertices, strip, DIM);
        let knob = 0.05;
        let knob_x = strip[0] + (strip[2] - knob) * (controls.steering + 1.0) * 0.5;
        quad(&mut vertices, [knob_x, strip[1] + 0.02, knob, strip[3] - 0.04], KNOB);
        for (box_, lit) in [
            (layout.brake, controls.brake > 0.0),
            (layout.throttle, controls.throttle > 0.0),
            (layout.handbrake, controls.handbrake),
            (layout.recover, controls.recover),
        ] {
            let [x, y, w, h] = box_;
            let inset = 0.02;
            let colour = if lit { HELD } else { DIM };
            quad(&mut vertices, [x + inset, y + inset, w - 2.0 * inset, h - 2.0 * inset], colour);
        }
        let take = vertices.len().min(OVERLAY_VERTICES);
        self.control_count = take as u32;
        self.overlay_count = self.control_count + self.text_count;
        if take > 0 {
            queue.write_buffer(&self.overlay_vertices, 0, bytemuck::cast_slice(&vertices[..take]));
        }
    }

    /// Why the textured pipeline could not be built, when it could not.
    pub fn texture_error(&self) -> Option<&str> {
        self.texture_error.as_deref()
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
                vertices.push(Vertex { position: [x, y, 0.0], colour, uv: [0.0, 0.0] });
            }
        }
        let take = vertices.len().min(OVERLAY_VERTICES - self.control_count as usize);
        self.text_count = take as u32;
        self.overlay_count = self.control_count + self.text_count;
        if take > 0 {
            let offset = self.control_count as u64 * std::mem::size_of::<Vertex>() as u64;
            queue.write_buffer(&self.overlay_vertices, offset, bytemuck::cast_slice(&vertices[..take]));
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
        pass.set_bind_group(1, &self.white, &[]);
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
    pub fn set_far(&mut self, device: &wgpu::Device, far: f32) {
        if (far - self.far).abs() < f32::EPSILON {
            return;
        }
        self.far = far;
        let (sky_vertices, sky_indices) = sky_buffers(device, far);
        self.sky_vertices = sky_vertices;
        self.sky_indices = sky_indices;
        self.sky_count = dome(far * SKY_RADIUS, SKY_SEGMENTS, SKY_RINGS).1.len() as u32;
    }

    /// Puts the camera where it sees the whole stage, or the cube when there is none, and the cube where the physics
    /// says it is.
    pub fn frame(&self, queue: &wgpu::Queue, cube_height: f32) {
        let aspect = self.width as f32 / self.height.max(1) as f32;
        let (eye, target, near, far) = match (&self.stage, self.chase.get()) {
            // A driven car is looked at from behind itself: the player's view wins over the stage's fit.
            (Some(_), Some(chase)) => (chase.eye, chase.target, chase.near, chase.far.max(self.far)),
            // The stage's own view reaches past its box; the draw distance is only a floor, never the clip that hid it.
            (Some(stage), None) => (stage.view.eye, stage.view.target, stage.view.near, stage.view.far.max(self.far)),
            (None, _) => ([7.0, 4.5, 9.0], [0.0, 1.0, 0.0], 0.1, self.far),
        };
        let projection = perspective(60f32.to_radians(), aspect, near, far);
        let view = look_at(eye, target, [0.0, 1.0, 0.0]);
        let view_proj = multiply(projection, view);
        queue.write_buffer(&self.camera, 0, &uniforms(view_proj, identity()));
        // The car's geometry is stage space, so its model moves it from where it was placed to where it is now.
        queue.write_buffer(&self.car_camera, 0, &uniforms(view_proj, self.car_model.get()));
        // The cube is the fallback scene: with a stage drawn it is neither seen nor worth updating.
        if self.stage.is_none() {
            let moved = cube(cube_height);
            let offset = self.cube_at * std::mem::size_of::<Vertex>() as u64;
            queue.write_buffer(&self.vertices, offset, bytemuck::cast_slice(&moved));
        }
    }

    /// Looks the frame at `view` instead of the stage's own fit, or at the stage's own fit with `None`.
    pub fn chase(&self, view: Option<stage::View>) {
        self.chase.set(view);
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
        pass.set_pipeline(&self.background_pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_bind_group(1, &self.white, &[]);
        pass.set_vertex_buffer(0, self.background_vertices.slice(..));
        pass.draw(0..6, 0..1);
        pass.set_pipeline(&self.sky_pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_bind_group(1, &self.white, &[]);
        pass.set_vertex_buffer(0, self.sky_vertices.slice(..));
        pass.set_index_buffer(self.sky_indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.sky_count, 0, 0..1);
        pass.set_pipeline(&self.pipeline);
        let mut submitted = 0;
        // One scene or the other: a stage replaces the test scene rather than standing on top of it.
        match &self.stage {
            Some(stage) => {
                pass.set_vertex_buffer(0, stage.vertices.slice(..));
                pass.set_index_buffer(stage.indices.slice(..), wgpu::IndexFormat::Uint32);
                if stage.batches.is_empty() {
                    pass.set_bind_group(1, &self.white, &[]);
                    pass.draw_indexed(0..stage.index_count, 0, 0..1);
                    submitted += stage.index_count / 3;
                }
                for batch in &stage.batches {
                    pass.set_bind_group(1, &batch.group, &[]);
                    pass.draw_indexed(batch.first..batch.first + batch.count, 0, 0..1);
                    submitted += batch.count / 3;
                }
            }
            None => {
                pass.set_vertex_buffer(0, self.vertices.slice(..));
                pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.set_bind_group(1, &self.white, &[]);
                pass.draw_indexed(0..self.index_count, 0, 0..1);
                submitted += self.index_count / 3;
            }
        }
        // The car last, over the stage, with its own uniform: the only mesh that moves.
        if let Some(car) = &self.car {
            pass.set_bind_group(0, &self.car_group, &[]);
            pass.set_vertex_buffer(0, car.vertices.slice(..));
            pass.set_index_buffer(car.indices.slice(..), wgpu::IndexFormat::Uint32);
            if car.batches.is_empty() {
                pass.set_bind_group(1, &self.white, &[]);
                pass.draw_indexed(0..car.index_count, 0, 0..1);
                submitted += car.index_count / 3;
            }
            for batch in &car.batches {
                pass.set_bind_group(1, &batch.group, &[]);
                pass.draw_indexed(batch.first..batch.first + batch.count, 0, 0..1);
                submitted += batch.count / 3;
            }
        }
        self.submitted.set(submitted);
    }

    /// Uploads the car: its triangles as loaded (stage space), and the pose it stands at.
    pub fn set_car(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        geometry: &stage::Drawable,
        model: Mat4,
        pictures: &std::collections::HashMap<u32, crate::textures::Texture>,
    ) -> Result<usize, String> {
        use wgpu::util::DeviceExt;
        let triangles = geometry.triangles();
        if triangles == 0 || geometry.positions.is_empty() {
            return Ok(0);
        }
        // A face with a picture is lit only: the picture is its colour. A face without one keeps the material's tint.
        let vertices = vertices_shaded(
            &geometry.positions,
            &geometry.uvs,
            &geometry.indices,
            &geometry.materials,
            |normal, material| {
                if pictures.contains_key(&material) {
                    shade_picture(normal)
                } else {
                    shade(normal, material)
                }
            },
        );
        let indices = &geometry.indices[..triangles * 3];
        let vertex_bytes = (vertices.len() * std::mem::size_of::<Vertex>()) as u64;
        let index_bytes = (indices.len() * std::mem::size_of::<u32>()) as u64;
        let limit = device.limits().max_buffer_size;
        if vertex_bytes > limit || index_bytes > limit {
            return Err(format!("the car's {vertex_bytes} bytes of vertices are over this GPU's {limit}-byte buffer"));
        }
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("car vertices"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("car indices"),
            contents: bytemuck::cast_slice(indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let batches = self.batches(device, queue, &geometry.materials, pictures);
        self.car = Some(CarMesh { vertices, indices: index_buffer, index_count: (triangles * 3) as u32, batches });
        self.car_model.set(model);
        Ok(triangles)
    }

    /// Moves the car: the model matrix its vertices are drawn with, written on the next frame.
    pub fn place_car(&self, model: Mat4) {
        self.car_model.set(model);
    }

    /// The car's triangles, when one has been uploaded.
    pub fn car_triangles(&self) -> u32 {
        self.car.as_ref().map_or(0, |car| car.index_count / 3)
    }

    /// The triangles the last frame submitted to the GPU.
    pub fn submitted(&self) -> u32 {
        self.submitted.get()
    }
}

/// A 1×1 white texture's bind group: what a material without a texture is drawn with.
#[cfg(target_os = "android")]
fn white_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("white"),
        size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    // A texture the GPU was never given is not white, it is whatever its memory held — on the A04e that was black, which
    // turned every material without a texture into a hole. The texel is written, not assumed.
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &[255u8, 255, 255, 255],
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: Some(1) },
        wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
    );
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("white"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&texture.create_view(&Default::default())),
            },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    })
}

/// A material's texture, uploaded with its mip chain, in a bind group. `None` when the GPU will not take it, and the
/// caller then draws that material with the white texel.
#[cfg(target_os = "android")]
fn material_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    texture: &crate::textures::Texture,
) -> Option<wgpu::BindGroup> {
    if texture.width == 0 || texture.height == 0 || texture.levels.is_empty() {
        return None;
    }
    let gpu = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("material"),
        size: wgpu::Extent3d { width: texture.width, height: texture.height, depth_or_array_layers: 1 },
        mip_level_count: texture.levels.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut width = texture.width;
    let mut height = texture.height;
    for (level, pixels) in texture.levels.iter().enumerate() {
        let expected = width as usize * height as usize * 4;
        if pixels.len() < expected {
            return None;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &gpu,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &pixels[..expected],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: Some(height) },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        width = (width / 2).max(1);
        height = (height / 2).max(1);
    }
    let view = gpu.create_view(&Default::default());
    Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("material"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    }))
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
                vertices.push(Vertex { position: [x0 + dx, 0.0, z0 + dz], colour, uv: [0.0, 0.0] });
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
        vertices.push(Vertex { position: [x, y + top, z], colour: CUBE, uv: [0.0, 0.0] });
    }
    vertices
}

/// The stage's positions as the scene's vertices, all in the one unlit colour it is drawn with until it has textures.
/// The stage's vertices with a shade from the face normals the indices give them.
/// The index buffer split into runs one bind group can draw: `(material, or `None` for the white texel, first index,
/// count)`. Neighbouring runs that resolve to the same group are merged, so a stage with no textures at all is one draw —
/// the cost it had before there were textures — and only real materials split the buffer.
fn runs(materials: &[u32], textured: impl Fn(u32) -> bool) -> Vec<(Option<u32>, u32, u32)> {
    let mut runs: Vec<(Option<u32>, u32, u32)> = Vec::new();
    for (triangle, material) in materials.iter().enumerate() {
        let key = if textured(*material) { Some(*material) } else { None };
        match runs.last_mut() {
            Some((run, _, count)) if *run == key => *count += 3,
            _ => runs.push((key, triangle as u32 * 3, 3)),
        }
    }
    runs
}

fn stage_vertices(positions: &[[f32; 3]], uvs: &[[f32; 2]], indices: &[u32], materials: &[u32]) -> Vec<Vertex> {
    vertices_shaded(positions, uvs, indices, materials, shade)
}

/// The stage's vertices, with the colour of each taken from `shade` instead of the stage's tint.
fn vertices_shaded(
    positions: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
    materials: &[u32],
    shade: impl Fn([f32; 3], u32) -> [f32; 3],
) -> Vec<Vertex> {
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
        .enumerate()
        .map(|(index, ((position, normal), material))| Vertex {
            position: *position,
            colour: shade(normal, material),
            uv: uvs.get(index).copied().unwrap_or([0.0, 0.0]),
        })
        .collect()
}

/// The stage's grey, darker where the face turns away from [`SUN`]; never black, so an unlit face still reads.
fn shade(normal: [f32; 3], material: u32) -> [f32; 3] {
    let base = tint(material);
    let value = lit(normal);
    [base[0] * value, base[1] * value, base[2] * value]
}

/// The light a face gets, 0.3 to 1.0 of full.
#[allow(clippy::neg_cmp_op_on_partial_ord)] // `!(x > 0.0)` is the NaN guard, and it reads as one
fn lit(normal: [f32; 3]) -> f32 {
    let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    let sun = (SUN[0] * SUN[0] + SUN[1] * SUN[1] + SUN[2] * SUN[2]).sqrt();
    if !(length > 0.0) || !length.is_finite() || !sun.is_finite() || sun == 0.0 {
        return 1.0;
    }
    let unit = [normal[0] / length, normal[1] / length, normal[2] / length];
    // The absolute dot: a stage's winding is not reliable, so a face is lit from whichever side it is seen.
    let lambert = ((unit[0] * SUN[0] + unit[1] * SUN[1] + unit[2] * SUN[2]) / sun).abs();
    0.30 + 0.70 * lambert
}

/// A face with a picture of its own: the picture carries the colour, so the vertex is the light alone. Multiplying a
/// livery by the stage's grey would make every car a dark one.
fn shade_picture(normal: [f32; 3]) -> [f32; 3] {
    let value = lit(normal);
    [value, value, value]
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
    fn a_pose_turns_the_nose_the_way_driving_turns_it() {
        // The one thing that must never drift apart: the direction the car is drawn facing, and the direction the
        // driving moves it in.
        for yaw in [0.0, 0.4, std::f32::consts::FRAC_PI_2, -1.1, 3.0] {
            let placed = pose([0.0; 3], yaw);
            let nose = [
                placed[0][0] * 0.0 + placed[1][0] * 0.0 + -placed[2][0],
                placed[0][1] * 0.0 + placed[1][1] * 0.0 + -placed[2][1],
                placed[0][2] * 0.0 + placed[1][2] * 0.0 + -placed[2][2],
            ];
            let forward = crate::drive::Car::at([0.0; 3], yaw).forward();
            for (drawn, driven) in nose.iter().zip(forward) {
                assert!((drawn - driven).abs() < 0.001, "yaw {yaw}: drawn {nose:?}, driven {forward:?}");
            }
        }
    }

    #[test]
    fn a_pose_on_flat_ground_is_the_flat_pose() {
        let flat = pose_on([10.0, 2.0, -3.0], 0.7, [0.0, 1.0, 0.0]);
        assert_eq!(flat, pose([10.0, 2.0, -3.0], 0.7), "flat ground is the plain pose");
    }

    #[test]
    fn a_pose_on_a_slope_stands_on_it_and_looks_up_it() {
        // A surface rising along -z (its normal leans towards +z), the car facing -z: it must point up the slope.
        let normal = [0.0, std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2];
        let placed = pose_on([0.0; 3], 0.0, normal);
        let column = |index: usize| [placed[index][0], placed[index][1], placed[index][2]];
        let (up, back) = (column(1), column(2));
        assert!(
            (up[0] - normal[0]).abs() < 0.01 && (up[2] - normal[2]).abs() < 0.01,
            "the car's up is the normal: {up:?}"
        );
        assert!(
            (back[0] * up[0] + back[1] * up[1] + back[2] * up[2]).abs() < 0.01,
            "its back lies on the surface: {back:?}"
        );
        // The model's nose is its -z, so the back points down the slope and the nose up it.
        assert!(back[1] < -0.5, "the back points down the slope: {back:?}");
        assert!(placed[0][0] > 0.99, "and the car's right is still its right: {}", placed[0][0]);
    }

    #[test]
    fn a_pose_moves_the_car_without_turning_the_stage() {
        let still = identity();
        assert_eq!(multiply(still, still), still, "the identity changes nothing");
        // A car at (10, 2, -3) turned a quarter turn: the model's +z, which points at its back, now runs along -x, so
        // its nose (the model's -z) looks along +x.
        let turned = pose([10.0, 2.0, -3.0], std::f32::consts::FRAC_PI_2);
        let placed = multiply(turned, still);
        assert_eq!([placed[3][0], placed[3][1], placed[3][2]], [10.0, 2.0, -3.0], "the position is the translation");
        assert!(placed[2][0] < -0.99, "a quarter turn puts the model's +z along -x: {}", placed[2][0]);
        assert!(placed[2][2].abs() < 0.01, "and leaves nothing of it along z: {}", placed[2][2]);
    }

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
        let vertices = stage_vertices(&positions, &[[0.0, 0.0]; 8], &indices, &materials);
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
        let vertices = stage_vertices(&positions, &[[0.0, 0.0]; 3], &[0, 1, 2], &[u32::MAX]);
        assert_eq!(vertices[0].colour, STAGE);
        assert!(vertices.iter().all(|vertex| vertex.colour.iter().all(|channel| channel.is_finite())));
    }

    #[test]
    fn each_material_gets_its_own_tint_and_the_same_material_keeps_it() {
        // Two flat quads, one per material: the second's triangles carry a different id.
        let positions =
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0], [2.0, 0.0, 0.0], [3.0, 0.0, 0.0], [3.0, 0.0, 1.0]];
        let indices = [0, 1, 2, 3, 4, 5];
        let vertices = stage_vertices(&positions, &[[0.0, 0.0]; 6], &indices, &[7, 9]);
        assert_eq!(vertices[0].colour, vertices[1].colour, "one material, one colour");
        assert_ne!(vertices[0].colour, vertices[3].colour, "two materials, two colours");
        // The same id is the same colour on every stage, and no id is black or blown out.
        let again = stage_vertices(&positions, &[[0.0, 0.0]; 6], &indices, &[7, 9]);
        assert_eq!(again[3].colour, vertices[3].colour, "the tint is a hash of the id, not a random");
        assert!(vertices.iter().all(|vertex| vertex.colour.iter().all(|channel| *channel > 0.1 && *channel < 1.0)));
    }

    #[test]
    fn a_draw_that_names_no_texture_keeps_the_plain_grey() {
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let tinted = stage_vertices(&positions, &[[0.0, 0.0]; 3], &[0, 1, 2], &[4]);
        let plain = stage_vertices(&positions, &[[0.0, 0.0]; 3], &[0, 1, 2], &[u32::MAX]);
        assert_ne!(tinted[0].colour, plain[0].colour, "an id tints; no id does not");
        assert_eq!(tint(u32::MAX), STAGE);
    }

    #[test]
    fn a_vertex_keeps_the_texture_coordinate_it_was_given() {
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let uvs = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let vertices = stage_vertices(&positions, &uvs, &[0, 1, 2], &[3]);
        assert_eq!(vertices.iter().map(|v| v.uv).collect::<Vec<_>>(), uvs.to_vec());
        // A vertex with no coordinate of its own gets the origin rather than a panic.
        let short = stage_vertices(&positions, &[[0.5, 0.5]], &[0, 1, 2], &[3]);
        assert_eq!(short[2].uv, [0.0, 0.0]);
    }

    #[test]
    fn a_material_with_no_texture_keeps_its_tint() {
        // The bind group hands such a material a white texel, so the vertex colour is what reaches the screen: this test
        // pins the colour side of that, which is the half the host can check.
        let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let vertices = stage_vertices(&positions, &[[0.0, 0.0]; 3], &[0, 1, 2], &[u32::MAX]);
        assert_eq!(vertices[0].colour, shade([0.0, 1.0, 0.0], u32::MAX), "no texture: the plain tint and its shade");
        assert_ne!(vertices[0].colour, [1.0, 1.0, 1.0], "not white, or the tint would be lost");
    }

    #[test]
    fn a_stage_with_no_textures_is_one_draw() {
        // Nothing loaded: every material resolves to the white texel, so the buffer is one run and the frame costs what
        // it cost before textures existed.
        let split = runs(&[4, 9, 12, 4], |_| false);
        assert_eq!(split, vec![(None, 0, 12)], "{split:?}");
    }

    #[test]
    fn only_textured_materials_split_the_draws() {
        let split = runs(&[1, 2, 1, 2], |material| material == 1);
        assert_eq!(split, vec![(Some(1), 0, 3), (None, 3, 3), (Some(1), 6, 3), (None, 9, 3)], "{split:?}");
        // Adjacent runs of one material stay one draw.
        let merged = runs(&[1, 1, 1], |_| true);
        assert_eq!(merged, vec![(Some(1), 0, 9)], "{merged:?}");
    }

    #[test]
    fn the_shader_has_the_entry_points_and_bindings_the_pipelines_name() {
        for entry in ["fn vs_main", "fn vs_screen", "fn fs_main"] {
            assert!(SHADER.contains(entry), "{entry} is missing from the shader");
        }
        for binding in [
            "@group(0) @binding(0) var<uniform> camera",
            "@group(1) @binding(0) var material_texture",
            "@group(1) @binding(1) var material_sampler",
        ] {
            assert!(SHADER.contains(binding), "{binding} is missing from the shader");
        }
        assert!(
            SHADER.contains("textureSample(material_texture, material_sampler, in.uv)"),
            "the fragment stage samples the material"
        );
    }

    #[test]
    fn an_empty_stage_makes_no_vertices() {
        assert!(stage_vertices(&[], &[], &[], &[]).is_empty());
    }

    #[test]
    fn the_dome_is_a_hemisphere_coloured_by_elevation() {
        let (vertices, indices) = dome(90.0, 8, 4);
        assert_eq!(vertices.len(), 9 * 5, "one vertex per segment and ring, plus the seam");
        assert_eq!(indices.len(), 8 * 4 * 6, "two triangles a cell");
        for vertex in &vertices {
            let [x, y, z] = vertex.position;
            let radius = (x * x + y * y + z * z).sqrt();
            assert!((radius - 90.0).abs() < 0.01, "{radius} is on the sphere");
            // The rim reaches below the horizon by the configured fraction, and no further.
            let lowest = -(SKY_BELOW_HORIZON * std::f32::consts::FRAC_PI_2).sin() * radius - 0.01;
            assert!(y >= lowest, "a vertex at {y} is below the rim");
        }
        // The horizon is the pale colour, the zenith the deep one.
        let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        assert!(close(vertices[0].colour, SKY_HORIZON), "the rim is the horizon colour: {:?}", vertices[0].colour);
        assert!(close(vertices[vertices.len() - 1].colour, SKY_ZENITH), "{:?}", vertices.last().unwrap().colour);
        assert!(indices.iter().all(|index| *index < vertices.len() as u32), "indices stay inside the mesh");
    }
}
