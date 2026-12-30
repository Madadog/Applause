//! egui's triangles on a canvas, through WebGL 2.
//!
//! What egui-wgpu draws in the app's own window, blended the same way and with
//! the same dither, so that both look alike. Written out here because every
//! renderer there is for a page goes through `wasm-bindgen`, which this build
//! has nothing of; Emscripten has OpenGL's own functions, and it takes few.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr};

use egui::epaint::{ClippedPrimitive, ImageData, ImageDelta, Primitive, Vertex};
use egui::{TextureFilter, TextureId, TextureWrapMode, TexturesDelta};

#[allow(non_snake_case)]
mod gl {
    use std::ffi::{c_char, c_int, c_uint, c_void};

    pub const TRIANGLES: c_uint = 0x0004;
    pub const ONE: c_uint = 1;
    pub const ONE_MINUS_SRC_ALPHA: c_uint = 0x0303;
    pub const ONE_MINUS_DST_ALPHA: c_uint = 0x0305;
    pub const BLEND: c_uint = 0x0BE2;
    pub const SCISSOR_TEST: c_uint = 0x0C11;
    pub const UNPACK_ALIGNMENT: c_uint = 0x0CF5;
    pub const MAX_TEXTURE_SIZE: c_uint = 0x0D33;
    pub const TEXTURE_2D: c_uint = 0x0DE1;
    pub const UNSIGNED_BYTE: c_uint = 0x1401;
    pub const UNSIGNED_INT: c_uint = 0x1405;
    pub const FLOAT: c_uint = 0x1406;
    pub const RGBA: c_uint = 0x1908;
    pub const NEAREST: c_int = 0x2600;
    pub const LINEAR: c_int = 0x2601;
    pub const TEXTURE_MAG_FILTER: c_uint = 0x2800;
    pub const TEXTURE_MIN_FILTER: c_uint = 0x2801;
    pub const TEXTURE_WRAP_S: c_uint = 0x2802;
    pub const TEXTURE_WRAP_T: c_uint = 0x2803;
    pub const REPEAT: c_int = 0x2901;
    pub const MIRRORED_REPEAT: c_int = 0x8370;
    pub const CLAMP_TO_EDGE: c_int = 0x812F;
    pub const COLOR_BUFFER_BIT: c_uint = 0x4000;
    pub const RGBA8: c_int = 0x8058;
    pub const ARRAY_BUFFER: c_uint = 0x8892;
    pub const ELEMENT_ARRAY_BUFFER: c_uint = 0x8893;
    pub const STREAM_DRAW: c_uint = 0x88E0;
    pub const FRAGMENT_SHADER: c_uint = 0x8B30;
    pub const VERTEX_SHADER: c_uint = 0x8B31;
    pub const LINK_STATUS: c_uint = 0x8B82;

    extern "C" {
        pub fn glActiveTexture(unit: c_uint);
        pub fn glAttachShader(program: c_uint, shader: c_uint);
        pub fn glBindBuffer(target: c_uint, buffer: c_uint);
        pub fn glBindTexture(target: c_uint, texture: c_uint);
        pub fn glBindVertexArray(array: c_uint);
        pub fn glBlendFuncSeparate(a: c_uint, b: c_uint, c: c_uint, d: c_uint);
        pub fn glBufferData(target: c_uint, size: isize, data: *const c_void, usage: c_uint);
        pub fn glClear(mask: c_uint);
        pub fn glClearColor(r: f32, g: f32, b: f32, a: f32);
        pub fn glCompileShader(shader: c_uint);
        pub fn glCreateProgram() -> c_uint;
        pub fn glCreateShader(kind: c_uint) -> c_uint;
        pub fn glDeleteTextures(n: c_int, textures: *const c_uint);
        pub fn glDisable(what: c_uint);
        pub fn glDrawElements(mode: c_uint, n: c_int, kind: c_uint, from: *const c_void);
        pub fn glEnable(what: c_uint);
        pub fn glEnableVertexAttribArray(at: c_uint);
        pub fn glGenBuffers(n: c_int, buffers: *mut c_uint);
        pub fn glGenTextures(n: c_int, textures: *mut c_uint);
        pub fn glGenVertexArrays(n: c_int, arrays: *mut c_uint);
        pub fn glGetIntegerv(what: c_uint, to: *mut c_int);
        pub fn glGetProgramiv(program: c_uint, what: c_uint, to: *mut c_int);
        pub fn glGetShaderInfoLog(s: c_uint, room: c_int, long: *mut c_int, to: *mut c_char);
        pub fn glGetUniformLocation(program: c_uint, name: *const c_char) -> c_int;
        pub fn glLinkProgram(program: c_uint);
        pub fn glPixelStorei(what: c_uint, to: c_int);
        pub fn glScissor(x: c_int, y: c_int, w: c_int, h: c_int);
        pub fn glShaderSource(s: c_uint, n: c_int, text: *const *const c_char, long: *const c_int);
        pub fn glTexImage2D(
            target: c_uint,
            level: c_int,
            inside: c_int,
            w: c_int,
            h: c_int,
            border: c_int,
            format: c_uint,
            kind: c_uint,
            data: *const c_void,
        );
        pub fn glTexParameteri(target: c_uint, what: c_uint, to: c_int);
        pub fn glTexSubImage2D(
            target: c_uint,
            level: c_int,
            x: c_int,
            y: c_int,
            w: c_int,
            h: c_int,
            format: c_uint,
            kind: c_uint,
            data: *const c_void,
        );
        pub fn glUniform2f(at: c_int, a: f32, b: f32);
        pub fn glUseProgram(program: c_uint);
        pub fn glVertexAttribPointer(
            at: c_uint,
            n: c_int,
            kind: c_uint,
            normal: bool,
            stride: c_int,
            from: *const c_void,
        );
        pub fn glViewport(x: c_int, y: c_int, w: c_int, h: c_int);
    }
}

/// Emscripten's `EmscriptenWebGLContextAttributes`.
#[repr(C)]
#[derive(Default)]
struct Attributes {
    alpha: bool,
    depth: bool,
    stencil: bool,
    antialias: bool,
    premultiplied_alpha: bool,
    preserve_drawing_buffer: bool,
    power_preference: c_int,
    fail_if_major_performance_caveat: bool,
    major_version: c_int,
    minor_version: c_int,
    enable_extensions_by_default: bool,
    explicit_swap_control: bool,
    proxy_context_to_main_thread: c_int,
    render_via_offscreen_back_buffer: bool,
    desynchronized: bool,
}

extern "C" {
    fn emscripten_webgl_init_context_attributes(to: *mut Attributes);
    fn emscripten_webgl_create_context(canvas: *const c_char, how: *const Attributes) -> isize;
    fn emscripten_webgl_make_context_current(context: isize) -> c_int;
}

const VERTEX: &CStr = c"#version 300 es
precision highp float;
uniform vec2 screen;
layout(location = 0) in vec2 pos;
layout(location = 1) in vec2 uv;
layout(location = 2) in vec4 color;
out vec2 v_uv;
out vec4 v_color;
void main() {
    gl_Position = vec4(2.0 * pos.x / screen.x - 1.0, 1.0 - 2.0 * pos.y / screen.y, 0.0, 1.0);
    v_uv = uv;
    v_color = color;
}";

const FRAGMENT: &CStr = c"#version 300 es
precision highp float;
uniform sampler2D picture;
in vec2 v_uv;
in vec4 v_color;
out vec4 color;
void main() {
    color = v_color * texture(picture, v_uv);
    // egui-wgpu's dither.
    float noise = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    color.rgb += (noise - 0.5) * 0.95 / 255.0;
}";

pub struct Painter {
    screen: c_int,
    textures: HashMap<TextureId, u32>,
    side: usize,
}

fn compile(kind: u32, text: &CStr) -> Result<u32, String> {
    let mut said = [0 as c_char; 1024];
    // SAFETY: strings that end, and a buffer as long as it is said to be.
    unsafe {
        let shader = gl::glCreateShader(kind);
        gl::glShaderSource(shader, 1, &text.as_ptr(), std::ptr::null());
        gl::glCompileShader(shader);
        gl::glGetShaderInfoLog(shader, 1023, std::ptr::null_mut(), said.as_mut_ptr());
        match said[0] {
            0 => Ok(shader),
            _ => Err(CStr::from_ptr(said.as_ptr()).to_string_lossy().into_owned()),
        }
    }
}

impl Painter {
    /// On `canvas`, which has to be this thread's.
    pub fn new(canvas: &CStr) -> Result<Self, String> {
        let mut how = Attributes::default();
        // SAFETY: OpenGL's own way of being set up, on one thread. What is
        // pointed to outlives each call.
        unsafe {
            emscripten_webgl_init_context_attributes(&mut how);
            how.alpha = false;
            how.depth = false;
            how.antialias = false;
            how.major_version = 2;
            let context = emscripten_webgl_create_context(canvas.as_ptr(), &how);
            if context <= 0 || emscripten_webgl_make_context_current(context) != 0 {
                return Err("this browser has no WebGL 2, or it is switched off".into());
            }
            let program = gl::glCreateProgram();
            gl::glAttachShader(program, compile(gl::VERTEX_SHADER, VERTEX)?);
            gl::glAttachShader(program, compile(gl::FRAGMENT_SHADER, FRAGMENT)?);
            gl::glLinkProgram(program);
            let mut linked = 0;
            gl::glGetProgramiv(program, gl::LINK_STATUS, &mut linked);
            if linked == 0 {
                return Err("its shaders do not link".into());
            }
            gl::glUseProgram(program);

            let (mut array, mut buffers) = (0, [0u32; 2]);
            gl::glGenVertexArrays(1, &mut array);
            gl::glBindVertexArray(array);
            gl::glGenBuffers(2, buffers.as_mut_ptr());
            gl::glBindBuffer(gl::ARRAY_BUFFER, buffers[0]);
            gl::glBindBuffer(gl::ELEMENT_ARRAY_BUFFER, buffers[1]);
            let stride = size_of::<Vertex>() as c_int;
            let parts = [
                (2, gl::FLOAT, false, std::mem::offset_of!(Vertex, pos)),
                (2, gl::FLOAT, false, std::mem::offset_of!(Vertex, uv)),
                (
                    4,
                    gl::UNSIGNED_BYTE,
                    true,
                    std::mem::offset_of!(Vertex, color),
                ),
            ];
            for (at, (n, kind, normal, from)) in parts.into_iter().enumerate() {
                gl::glEnableVertexAttribArray(at as u32);
                gl::glVertexAttribPointer(
                    at as u32,
                    n,
                    kind,
                    normal,
                    stride,
                    from as *const c_void,
                );
            }

            gl::glEnable(gl::BLEND);
            gl::glBlendFuncSeparate(
                gl::ONE,
                gl::ONE_MINUS_SRC_ALPHA,
                gl::ONE_MINUS_DST_ALPHA,
                gl::ONE,
            );
            gl::glActiveTexture(0x84C0);
            gl::glPixelStorei(gl::UNPACK_ALIGNMENT, 1);
            gl::glClearColor(0.0, 0.0, 0.0, 1.0);
            let mut side = 0;
            gl::glGetIntegerv(gl::MAX_TEXTURE_SIZE, &mut side);
            Ok(Self {
                screen: gl::glGetUniformLocation(program, c"screen".as_ptr()),
                textures: HashMap::new(),
                side: side.max(2048) as usize,
            })
        }
    }

    pub fn max_texture_side(&self) -> usize {
        self.side
    }

    /// Draw a frame on all of the canvas, which is `size` pixels.
    pub fn paint(
        &mut self,
        size: (i32, i32),
        scale: f32,
        shapes: &[ClippedPrimitive],
        textures: &TexturesDelta,
    ) {
        for (id, delta) in &textures.set {
            self.keep(*id, delta);
        }
        // SAFETY: the context is this thread's, and each buffer is as long as
        // it is said to be.
        unsafe {
            gl::glViewport(0, 0, size.0, size.1);
            gl::glDisable(gl::SCISSOR_TEST);
            gl::glClear(gl::COLOR_BUFFER_BIT);
            gl::glEnable(gl::SCISSOR_TEST);
            gl::glUniform2f(self.screen, size.0 as f32 / scale, size.1 as f32 / scale);
        }
        for ClippedPrimitive {
            clip_rect,
            primitive,
        } in shapes
        {
            // Nothing of the app's draws for itself.
            let Primitive::Mesh(mesh) = primitive else {
                continue;
            };
            let Some(texture) = self.textures.get(&mesh.texture_id) else {
                continue;
            };
            let px = |at: f32, most: i32| ((at * scale).round() as i32).clamp(0, most);
            let (left, right) = (px(clip_rect.min.x, size.0), px(clip_rect.max.x, size.0));
            let (top, foot) = (px(clip_rect.min.y, size.1), px(clip_rect.max.y, size.1));
            if left >= right || top >= foot || mesh.indices.is_empty() {
                continue;
            }
            // SAFETY: as above.
            unsafe {
                gl::glScissor(left, size.1 - foot, right - left, foot - top);
                gl::glBindTexture(gl::TEXTURE_2D, *texture);
                gl::glBufferData(
                    gl::ARRAY_BUFFER,
                    std::mem::size_of_val(&mesh.vertices[..]) as isize,
                    mesh.vertices.as_ptr().cast(),
                    gl::STREAM_DRAW,
                );
                gl::glBufferData(
                    gl::ELEMENT_ARRAY_BUFFER,
                    std::mem::size_of_val(&mesh.indices[..]) as isize,
                    mesh.indices.as_ptr().cast(),
                    gl::STREAM_DRAW,
                );
                let n = mesh.indices.len() as c_int;
                gl::glDrawElements(gl::TRIANGLES, n, gl::UNSIGNED_INT, std::ptr::null());
            }
        }
        for id in &textures.free {
            if let Some(texture) = self.textures.remove(id) {
                // SAFETY: one of ours, and nothing draws with it any more.
                unsafe { gl::glDeleteTextures(1, &texture) };
            }
        }
    }

    fn keep(&mut self, id: TextureId, delta: &ImageDelta) {
        let ImageData::Color(image) = &delta.image;
        let [w, h] = image.size.map(|n| n as c_int);
        let pixels = image.pixels.as_ptr().cast();
        let filter = |f| match f {
            TextureFilter::Nearest => gl::NEAREST,
            TextureFilter::Linear => gl::LINEAR,
        };
        let wrap = match delta.options.wrap_mode {
            TextureWrapMode::ClampToEdge => gl::CLAMP_TO_EDGE,
            TextureWrapMode::Repeat => gl::REPEAT,
            TextureWrapMode::MirroredRepeat => gl::MIRRORED_REPEAT,
        };
        // SAFETY: `image` has as many pixels as it says, of four bytes each.
        unsafe {
            let texture = *self.textures.entry(id).or_insert_with(|| {
                let mut new = 0;
                gl::glGenTextures(1, &mut new);
                new
            });
            gl::glBindTexture(gl::TEXTURE_2D, texture);
            if let Some([x, y]) = delta.pos.map(|at| at.map(|n| n as c_int)) {
                let (format, kind) = (gl::RGBA, gl::UNSIGNED_BYTE);
                gl::glTexSubImage2D(gl::TEXTURE_2D, 0, x, y, w, h, format, kind, pixels);
                return;
            }
            for (what, to) in [
                (gl::TEXTURE_MAG_FILTER, filter(delta.options.magnification)),
                (gl::TEXTURE_MIN_FILTER, filter(delta.options.minification)),
                (gl::TEXTURE_WRAP_S, wrap),
                (gl::TEXTURE_WRAP_T, wrap),
            ] {
                gl::glTexParameteri(gl::TEXTURE_2D, what, to);
            }
            let (inside, format, kind) = (gl::RGBA8, gl::RGBA, gl::UNSIGNED_BYTE);
            gl::glTexImage2D(gl::TEXTURE_2D, 0, inside, w, h, 0, format, kind, pixels);
        }
    }
}
