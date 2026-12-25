//! mpv draws into a texture, so egui can round its corners

use eframe::{
    egui::{self, Color32, CornerRadius, PaintCallback, Rect, TextureId, epaint::RectShape, pos2},
    egui_glow,
    glow::{self, HasContext as _},
};
use orang_core::{mpv_ffi, player::Player};
use std::{
    ffi::{CStr, c_char, c_int, c_void},
    ptr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

type ProcAddrFn = Arc<dyn Fn(&CStr) -> *const c_void + Send + Sync>;

struct ProcAddrContext {
    loader: Option<ProcAddrFn>,
}

struct UpdateCallbackContext {
    egui_ctx: egui::Context,
    dirty: Arc<AtomicBool>,
    on_frame_ready: Option<Arc<dyn Fn() + Send + Sync>>,
}

unsafe extern "C" fn mpv_get_proc_address(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    if name.is_null() {
        return ptr::null_mut();
    }
    if !ctx.is_null() {
        let holder = unsafe { &*(ctx as *const ProcAddrContext) };
        if let Some(loader) = &holder.loader {
            let cstr = unsafe { CStr::from_ptr(name) };
            let ptr = loader(cstr);
            if !ptr.is_null() {
                return ptr as *mut c_void;
            }
        }
    }
    #[cfg(unix)]
    {
        // some GLX and EGL loaders leave out the core functions
        let sym = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name) };
        if !sym.is_null() {
            return sym;
        }
    }
    ptr::null_mut()
}

unsafe extern "C" fn mpv_update_callback(cb_ctx: *mut c_void) {
    if cb_ctx.is_null() {
        return;
    }
    // no mpv call is allowed in here, see mpv/render.h
    let ctx = unsafe { &*(cb_ctx as *const UpdateCallbackContext) };
    ctx.dirty.store(true, Ordering::Release);
    ctx.egui_ctx.request_repaint();
    if let Some(cb) = &ctx.on_frame_ready {
        cb();
    }
}

struct VideoState {
    mpv_render_ctx: *mut mpv_ffi::mpv_render_context,
    proc_addr_ctx: *mut ProcAddrContext,
    update_cb_ctx: *mut UpdateCallbackContext,

    fbo: Option<glow::Framebuffer>,
    texture: Option<glow::Texture>,
    texture_id: Option<TextureId>,
    texture_owned_by_painter: bool,
    size: (i32, i32),

    dirty: Arc<AtomicBool>,
    rendered_once: bool,
    destroyed: bool,
}

// SAFETY: gl and mpv calls stay on the ui thread, a mutex guards the rest
unsafe impl Send for VideoState {}

impl Default for VideoState {
    fn default() -> Self {
        Self {
            mpv_render_ctx: ptr::null_mut(),
            proc_addr_ctx: ptr::null_mut(),
            update_cb_ctx: ptr::null_mut(),
            fbo: None,
            texture: None,
            texture_id: None,
            texture_owned_by_painter: false,
            size: (0, 0),
            dirty: Arc::new(AtomicBool::new(false)),
            rendered_once: false,
            destroyed: false,
        }
    }
}

impl VideoState {
    fn destroy_inner(&mut self, gl: Option<&glow::Context>) {
        if self.destroyed {
            return;
        }
        self.destroyed = true;

        if !self.mpv_render_ctx.is_null() {
            let ctx = self.mpv_render_ctx;
            self.mpv_render_ctx = ptr::null_mut();
            unsafe {
                // the callback goes first, the boxes it points to are freed below
                mpv_ffi::mpv_render_context_set_update_callback(ctx, None, ptr::null_mut());
                mpv_ffi::mpv_render_context_free(ctx);
            }
        }

        if !self.update_cb_ctx.is_null() {
            let ptr = self.update_cb_ctx;
            self.update_cb_ctx = ptr::null_mut();
            unsafe {
                drop(Box::from_raw(ptr));
            }
        }

        if !self.proc_addr_ctx.is_null() {
            let ptr = self.proc_addr_ctx;
            self.proc_addr_ctx = ptr::null_mut();
            unsafe {
                drop(Box::from_raw(ptr));
            }
        }

        if let Some(gl) = gl {
            unsafe {
                if let Some(fbo) = self.fbo.take() {
                    gl.delete_framebuffer(fbo);
                }
                if let Some(tex) = self.texture.take() {
                    // once registered egui_glow deletes the texture itself
                    if !self.texture_owned_by_painter {
                        gl.delete_texture(tex);
                    }
                }
            }
        } else {
            self.fbo = None;
            self.texture = None;
        }
        self.texture_id = None;
        self.size = (0, 0);
        self.rendered_once = false;
    }

    fn ensure_fbo_size(&mut self, gl: &glow::Context, w: i32, h: i32) -> bool {
        let (Some(fbo), Some(tex)) = (self.fbo, self.texture) else {
            return false;
        };
        if self.size == (w, h) {
            return false;
        }
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                w,
                h,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(tex),
                0,
            );
            gl.disable(glow::SCISSOR_TEST);
            gl.viewport(0, 0, w, h);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
        self.size = (w, h);
        true
    }
}

impl Drop for VideoState {
    fn drop(&mut self) {
        self.destroy_inner(None);
    }
}

pub struct VideoRenderer {
    inner: Arc<Mutex<VideoState>>,
}

impl Default for VideoRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl VideoRenderer {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(VideoState::default())),
        }
    }

    pub fn from_player(
        cc: &eframe::CreationContext<'_>,
        player: &Arc<Player>,
    ) -> Result<Self, String> {
        let mut renderer = Self::new();
        renderer.init_for_player(cc, player)?;
        Ok(renderer)
    }

    pub fn init_for_player(
        &mut self,
        cc: &eframe::CreationContext<'_>,
        player: &Arc<Player>,
    ) -> Result<(), String> {
        let p = Arc::clone(player);
        self.init(
            cc,
            player.mpv_handle(),
            Some(Arc::new(move || p.notify_frame_ready())),
        )?;
        player.video_output_ready();
        Ok(())
    }

    pub fn init(
        &mut self,
        cc: &eframe::CreationContext<'_>,
        mpv_handle: *mut mpv_ffi::mpv_handle,
        on_frame_ready: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<(), String> {
        self.init_with_display(
            cc,
            mpv_handle,
            ptr::null_mut(),
            ptr::null_mut(),
            on_frame_ready,
        )
    }

    /// the display pointers let mpv decode straight on the gpu
    pub fn init_with_display(
        &mut self,
        cc: &eframe::CreationContext<'_>,
        mpv_handle: *mut mpv_ffi::mpv_handle,
        x11_display: *mut c_void,
        wl_display: *mut c_void,
        on_frame_ready: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<(), String> {
        if mpv_handle.is_null() {
            return Err("mpv handle is null".into());
        }
        let gl = cc
            .gl
            .as_ref()
            .ok_or_else(|| "eframe glow OpenGL context is unavailable".to_string())?;

        let mut state = self.inner.lock().unwrap();
        if !state.mpv_render_ctx.is_null() {
            return Ok(());
        }
        state.destroyed = false;

        let (fbo, texture) = unsafe {
            let fbo = gl
                .create_framebuffer()
                .map_err(|e| format!("create_framebuffer failed: {e}"))?;
            let tex = gl.create_texture().map_err(|e| {
                gl.delete_framebuffer(fbo);
                format!("create_texture failed: {e}")
            })?;
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                2,
                2,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(tex),
                0,
            );
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.bind_texture(glow::TEXTURE_2D, None);
            (fbo, tex)
        };

        let proc_ctx = Box::into_raw(Box::new(ProcAddrContext {
            loader: cc.get_proc_address.clone(),
        }));

        let mut gl_init = mpv_ffi::mpv_opengl_init_params {
            get_proc_address: Some(mpv_get_proc_address),
            get_proc_address_ctx: proc_ctx as *mut c_void,
        };

        let mut params = Vec::with_capacity(5);
        params.push(mpv_ffi::mpv_render_param::new(
            mpv_ffi::MPV_RENDER_PARAM_API_TYPE,
            mpv_ffi::MPV_RENDER_API_TYPE_OPENGL.as_ptr() as *mut c_void,
        ));
        params.push(mpv_ffi::mpv_render_param::new(
            mpv_ffi::MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
            (&mut gl_init as *mut mpv_ffi::mpv_opengl_init_params).cast(),
        ));
        if !x11_display.is_null() {
            params.push(mpv_ffi::mpv_render_param::new(
                mpv_ffi::MPV_RENDER_PARAM_X11_DISPLAY,
                x11_display,
            ));
        }
        if !wl_display.is_null() {
            params.push(mpv_ffi::mpv_render_param::new(
                mpv_ffi::MPV_RENDER_PARAM_WL_DISPLAY,
                wl_display,
            ));
        }
        params.push(mpv_ffi::mpv_render_param::INVALID);

        let mut render_ctx: *mut mpv_ffi::mpv_render_context = ptr::null_mut();
        let rc = unsafe {
            mpv_ffi::mpv_render_context_create(&mut render_ctx, mpv_handle, params.as_mut_ptr())
        };
        if rc < 0 || render_ctx.is_null() {
            unsafe {
                drop(Box::from_raw(proc_ctx));
                gl.delete_framebuffer(fbo);
                gl.delete_texture(texture);
            }
            return Err(format!(
                "mpv_render_context_create failed: {}",
                mpv_ffi::error_string(rc)
            ));
        }

        let update_ctx = Box::into_raw(Box::new(UpdateCallbackContext {
            egui_ctx: cc.egui_ctx.clone(),
            dirty: Arc::clone(&state.dirty),
            on_frame_ready,
        }));

        unsafe {
            mpv_ffi::mpv_render_context_set_update_callback(
                render_ctx,
                Some(mpv_update_callback),
                update_ctx as *mut c_void,
            );
        }

        state.mpv_render_ctx = render_ctx;
        state.proc_addr_ctx = proc_ctx;
        state.update_cb_ctx = update_ctx;
        state.fbo = Some(fbo);
        state.texture = Some(texture);
        state.size = (2, 2);
        state.rendered_once = false;
        Ok(())
    }

    pub fn paint(
        &mut self,
        ui: &mut egui::Ui,
        frame: &mut eframe::Frame,
        rect: Rect,
        radius: f32,
    ) {
        if !rect.is_positive() || !ui.is_rect_visible(rect) {
            return;
        }

        let cr = CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8);
        // black until the first frame
        ui.painter().rect_filled(rect, cr, Color32::BLACK);

        let tex_id = {
            let mut state = self.inner.lock().unwrap();
            if state.destroyed || state.mpv_render_ctx.is_null() {
                return;
            }
            if state.texture_id.is_none() {
                if let Some(tex) = state.texture {
                    let id = frame.register_native_glow_texture(tex);
                    state.texture_id = Some(id);
                    state.texture_owned_by_painter = true;
                }
            }
            state.texture_id
        };

        let ppp = ui.ctx().pixels_per_point();
        let target_w = (rect.width() * ppp).round().max(2.0) as i32;
        let target_h = (rect.height() * ppp).round().max(2.0) as i32;

        let inner = Arc::clone(&self.inner);
        let cb = egui_glow::CallbackFn::new(move |_info, painter| {
            let gl = painter.gl();
            let mut state = inner.lock().unwrap();
            if state.destroyed || state.mpv_render_ctx.is_null() {
                return;
            }
            let max_side = (painter.max_texture_side() as i32).max(2);
            let w = target_w.clamp(2, max_side);
            let h = target_h.clamp(2, max_side);

            let resized = state.ensure_fbo_size(gl, w, h);
            let ctx = state.mpv_render_ctx;
            let update_flags = unsafe { mpv_ffi::mpv_render_context_update(ctx) };
            let dirty = state.dirty.swap(false, Ordering::AcqRel);
            let should_render = resized
                || dirty
                || !state.rendered_once
                || (update_flags & mpv_ffi::MPV_RENDER_UPDATE_FRAME) != 0;

            if should_render {
                if let Some(fbo) = state.fbo {
                    unsafe {
                        // libmpv wants the default gl state, see mpv/render_gl.h
                        gl.disable(glow::SCISSOR_TEST);
                        gl.disable(glow::BLEND);
                        gl.disable(glow::DEPTH_TEST);
                        gl.disable(glow::CULL_FACE);
                        if gl.version().major >= 3 {
                            gl.bind_vertex_array(None);
                        }
                        gl.use_program(None);
                        gl.bind_buffer(glow::ARRAY_BUFFER, None);
                        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, None);
                        gl.active_texture(glow::TEXTURE0);
                        gl.bind_texture(glow::TEXTURE_2D, None);
                        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);

                        let mut fbo_param = mpv_ffi::mpv_opengl_fbo {
                            fbo: fbo.0.get() as c_int,
                            w,
                            h,
                            internal_format: glow::RGBA8 as c_int,
                        };
                        let mut flip_y: c_int = 0;
                        let mut block_for_target_time: c_int = 0;
                        let mut params = [
                            mpv_ffi::mpv_render_param::new(
                                mpv_ffi::MPV_RENDER_PARAM_OPENGL_FBO,
                                (&mut fbo_param as *mut mpv_ffi::mpv_opengl_fbo).cast(),
                            ),
                            mpv_ffi::mpv_render_param::new(
                                mpv_ffi::MPV_RENDER_PARAM_FLIP_Y,
                                (&mut flip_y as *mut c_int).cast(),
                            ),
                            mpv_ffi::mpv_render_param::new(
                                mpv_ffi::MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                                (&mut block_for_target_time as *mut c_int).cast(),
                            ),
                            mpv_ffi::mpv_render_param::INVALID,
                        ];
                        mpv_ffi::mpv_render_context_render(ctx, params.as_mut_ptr());
                    }
                    state.rendered_once = true;
                }
            }

            // egui_glow goes on painting after this and needs its state back
            unsafe {
                gl.bind_framebuffer(glow::FRAMEBUFFER, painter.intermediate_fbo());
                if gl.version().major >= 3 {
                    gl.bind_vertex_array(None);
                }
                gl.use_program(None);
                gl.bind_buffer(glow::ARRAY_BUFFER, None);
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, None);
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, None);
            }
        });

        ui.painter().add(PaintCallback {
            rect,
            callback: Arc::new(cb),
        });

        if let Some(id) = tex_id {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter()
                .add(RectShape::filled(rect, cr, Color32::WHITE).with_texture(id, uv));
        }
    }

    /// call it while gl is current and before the player drops
    pub fn destroy(&mut self, gl: Option<&glow::Context>) {
        if let Ok(mut state) = self.inner.lock() {
            state.destroy_inner(gl);
        }
    }
}
