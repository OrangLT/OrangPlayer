#![allow(non_camel_case_types, non_snake_case, dead_code)]

use serde_json::{Map, Number, Value};
use std::ffi::{CStr, c_char, c_double, c_int, c_ulong, c_void};
use std::marker::{PhantomData, PhantomPinned};

#[repr(C)]
pub struct mpv_handle {
    _data: [u8; 0],
    _marker: PhantomData<(*mut u8, PhantomPinned)>,
}

#[repr(C)]
pub struct mpv_render_context {
    _data: [u8; 0],
    _marker: PhantomData<(*mut u8, PhantomPinned)>,
}

pub type mpv_error = c_int;

pub const MPV_ERROR_SUCCESS: mpv_error = 0;
pub const MPV_ERROR_EVENT_QUEUE_FULL: mpv_error = -1;
pub const MPV_ERROR_NOMEM: mpv_error = -2;
pub const MPV_ERROR_UNINITIALIZED: mpv_error = -3;
pub const MPV_ERROR_INVALID_PARAMETER: mpv_error = -4;
pub const MPV_ERROR_OPTION_NOT_FOUND: mpv_error = -5;
pub const MPV_ERROR_OPTION_FORMAT: mpv_error = -6;
pub const MPV_ERROR_OPTION_ERROR: mpv_error = -7;
pub const MPV_ERROR_PROPERTY_NOT_FOUND: mpv_error = -8;
pub const MPV_ERROR_PROPERTY_FORMAT: mpv_error = -9;
pub const MPV_ERROR_PROPERTY_UNAVAILABLE: mpv_error = -10;
pub const MPV_ERROR_PROPERTY_ERROR: mpv_error = -11;
pub const MPV_ERROR_COMMAND: mpv_error = -12;
pub const MPV_ERROR_LOADING_FAILED: mpv_error = -13;
pub const MPV_ERROR_AO_INIT_FAILED: mpv_error = -14;
pub const MPV_ERROR_VO_INIT_FAILED: mpv_error = -15;
pub const MPV_ERROR_NOTHING_TO_PLAY: mpv_error = -16;
pub const MPV_ERROR_UNKNOWN_FORMAT: mpv_error = -17;
pub const MPV_ERROR_UNSUPPORTED: mpv_error = -18;
pub const MPV_ERROR_NOT_IMPLEMENTED: mpv_error = -19;
pub const MPV_ERROR_GENERIC: mpv_error = -20;

pub type mpv_format = c_int;

pub const MPV_FORMAT_NONE: mpv_format = 0;
pub const MPV_FORMAT_STRING: mpv_format = 1;
pub const MPV_FORMAT_OSD_STRING: mpv_format = 2;
pub const MPV_FORMAT_FLAG: mpv_format = 3;
pub const MPV_FORMAT_INT64: mpv_format = 4;
pub const MPV_FORMAT_DOUBLE: mpv_format = 5;
pub const MPV_FORMAT_NODE: mpv_format = 6;
pub const MPV_FORMAT_NODE_ARRAY: mpv_format = 7;
pub const MPV_FORMAT_NODE_MAP: mpv_format = 8;
pub const MPV_FORMAT_BYTE_ARRAY: mpv_format = 9;

pub type mpv_event_id = c_int;

pub const MPV_EVENT_NONE: mpv_event_id = 0;
pub const MPV_EVENT_SHUTDOWN: mpv_event_id = 1;
pub const MPV_EVENT_LOG_MESSAGE: mpv_event_id = 2;
pub const MPV_EVENT_GET_PROPERTY_REPLY: mpv_event_id = 3;
pub const MPV_EVENT_SET_PROPERTY_REPLY: mpv_event_id = 4;
pub const MPV_EVENT_COMMAND_REPLY: mpv_event_id = 5;
pub const MPV_EVENT_START_FILE: mpv_event_id = 6;
pub const MPV_EVENT_END_FILE: mpv_event_id = 7;
pub const MPV_EVENT_FILE_LOADED: mpv_event_id = 8;
pub const MPV_EVENT_IDLE: mpv_event_id = 11;
pub const MPV_EVENT_TICK: mpv_event_id = 14;
pub const MPV_EVENT_CLIENT_MESSAGE: mpv_event_id = 16;
pub const MPV_EVENT_VIDEO_RECONFIG: mpv_event_id = 17;
pub const MPV_EVENT_AUDIO_RECONFIG: mpv_event_id = 18;
pub const MPV_EVENT_SEEK: mpv_event_id = 20;
pub const MPV_EVENT_PLAYBACK_RESTART: mpv_event_id = 21;
pub const MPV_EVENT_PROPERTY_CHANGE: mpv_event_id = 22;
pub const MPV_EVENT_QUEUE_OVERFLOW: mpv_event_id = 24;
pub const MPV_EVENT_HOOK: mpv_event_id = 25;

pub type mpv_log_level = c_int;

pub const MPV_LOG_LEVEL_NONE: mpv_log_level = 0;
pub const MPV_LOG_LEVEL_FATAL: mpv_log_level = 10;
pub const MPV_LOG_LEVEL_ERROR: mpv_log_level = 20;
pub const MPV_LOG_LEVEL_WARN: mpv_log_level = 30;
pub const MPV_LOG_LEVEL_INFO: mpv_log_level = 40;
pub const MPV_LOG_LEVEL_V: mpv_log_level = 50;
pub const MPV_LOG_LEVEL_DEBUG: mpv_log_level = 60;
pub const MPV_LOG_LEVEL_TRACE: mpv_log_level = 70;

pub type mpv_end_file_reason = c_int;

pub const MPV_END_FILE_REASON_EOF: mpv_end_file_reason = 0;
pub const MPV_END_FILE_REASON_STOP: mpv_end_file_reason = 2;
pub const MPV_END_FILE_REASON_QUIT: mpv_end_file_reason = 3;
pub const MPV_END_FILE_REASON_ERROR: mpv_end_file_reason = 4;
pub const MPV_END_FILE_REASON_REDIRECT: mpv_end_file_reason = 5;

pub type mpv_render_param_type = c_int;

pub const MPV_RENDER_PARAM_INVALID: mpv_render_param_type = 0;
pub const MPV_RENDER_PARAM_API_TYPE: mpv_render_param_type = 1;
pub const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: mpv_render_param_type = 2;
pub const MPV_RENDER_PARAM_OPENGL_FBO: mpv_render_param_type = 3;
pub const MPV_RENDER_PARAM_FLIP_Y: mpv_render_param_type = 4;
pub const MPV_RENDER_PARAM_DEPTH: mpv_render_param_type = 5;
pub const MPV_RENDER_PARAM_ICC_PROFILE: mpv_render_param_type = 6;
pub const MPV_RENDER_PARAM_AMBIENT_LIGHT: mpv_render_param_type = 7;
pub const MPV_RENDER_PARAM_X11_DISPLAY: mpv_render_param_type = 8;
pub const MPV_RENDER_PARAM_WL_DISPLAY: mpv_render_param_type = 9;
pub const MPV_RENDER_PARAM_ADVANCED_CONTROL: mpv_render_param_type = 10;
pub const MPV_RENDER_PARAM_NEXT_FRAME_INFO: mpv_render_param_type = 11;
pub const MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME: mpv_render_param_type = 12;
pub const MPV_RENDER_PARAM_SKIP_RENDERING: mpv_render_param_type = 13;
pub const MPV_RENDER_PARAM_DRM_DISPLAY: mpv_render_param_type = 14;
pub const MPV_RENDER_PARAM_DRM_DRAW_SURFACE_SIZE: mpv_render_param_type = 15;
pub const MPV_RENDER_PARAM_DRM_DISPLAY_V2: mpv_render_param_type = 16;
pub const MPV_RENDER_PARAM_SW_SIZE: mpv_render_param_type = 17;
pub const MPV_RENDER_PARAM_SW_FORMAT: mpv_render_param_type = 18;
pub const MPV_RENDER_PARAM_SW_STRIDE: mpv_render_param_type = 19;
pub const MPV_RENDER_PARAM_SW_POINTER: mpv_render_param_type = 20;

pub const MPV_RENDER_API_TYPE_OPENGL: &CStr = c"opengl";
pub const MPV_RENDER_API_TYPE_SW: &CStr = c"sw";

pub const MPV_RENDER_UPDATE_FRAME: u64 = 1 << 0;

pub const MPV_RENDER_FRAME_INFO_PRESENT: u64 = 1 << 0;
pub const MPV_RENDER_FRAME_INFO_REDRAW: u64 = 1 << 1;
pub const MPV_RENDER_FRAME_INFO_REPEAT: u64 = 1 << 2;
pub const MPV_RENDER_FRAME_INFO_BLOCK_VSYNC: u64 = 1 << 3;

#[repr(C)]
#[derive(Copy, Clone)]
pub union mpv_node_u {
    pub string: *mut c_char,
    pub flag: c_int,
    pub int64: i64,
    pub double_: c_double,
    pub list: *mut mpv_node_list,
    pub ba: *mut mpv_byte_array,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_node {
    pub u: mpv_node_u,
    pub format: mpv_format,
}

#[repr(C)]
pub struct mpv_node_list {
    pub num: c_int,
    pub values: *mut mpv_node,
    pub keys: *mut *mut c_char,
}

#[repr(C)]
pub struct mpv_byte_array {
    pub data: *mut c_void,
    pub size: usize,
}

#[repr(C)]
pub struct mpv_event_property {
    pub name: *const c_char,
    pub format: mpv_format,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_event_log_message {
    pub prefix: *const c_char,
    pub level: *const c_char,
    pub text: *const c_char,
    pub log_level: mpv_log_level,
}

#[repr(C)]
pub struct mpv_event_start_file {
    pub playlist_entry_id: i64,
}

#[repr(C)]
pub struct mpv_event_end_file {
    pub reason: mpv_end_file_reason,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

#[repr(C)]
pub struct mpv_event_client_message {
    pub num_args: c_int,
    pub args: *mut *const c_char,
}

#[repr(C)]
pub struct mpv_event_hook {
    pub name: *const c_char,
    pub id: u64,
}

#[repr(C)]
pub struct mpv_event_command {
    pub result: mpv_node,
}

#[repr(C)]
pub struct mpv_event {
    pub event_id: mpv_event_id,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_render_param {
    pub type_: mpv_render_param_type,
    pub data: *mut c_void,
}

impl mpv_render_param {
    pub const INVALID: Self = Self {
        type_: MPV_RENDER_PARAM_INVALID,
        data: std::ptr::null_mut(),
    };

    pub const fn new(type_: mpv_render_param_type, data: *mut c_void) -> Self {
        Self { type_, data }
    }
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_render_frame_info {
    pub flags: u64,
    pub target_time: i64,
}

pub type mpv_get_proc_address_fn =
    Option<unsafe extern "C" fn(ctx: *mut c_void, name: *const c_char) -> *mut c_void>;

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_opengl_init_params {
    pub get_proc_address: mpv_get_proc_address_fn,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct mpv_opengl_fbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

pub type mpv_wakeup_cb = Option<unsafe extern "C" fn(d: *mut c_void)>;
pub type mpv_render_update_fn = Option<unsafe extern "C" fn(cb_ctx: *mut c_void)>;

unsafe extern "C" {
    pub fn mpv_client_api_version() -> c_ulong;
    pub fn mpv_error_string(error: c_int) -> *const c_char;
    pub fn mpv_free(data: *mut c_void);
    pub fn mpv_free_node_contents(node: *mut mpv_node);

    pub fn mpv_create() -> *mut mpv_handle;
    pub fn mpv_initialize(ctx: *mut mpv_handle) -> c_int;
    pub fn mpv_destroy(ctx: *mut mpv_handle);
    pub fn mpv_terminate_destroy(ctx: *mut mpv_handle);

    pub fn mpv_set_option(
        ctx: *mut mpv_handle,
        name: *const c_char,
        format: mpv_format,
        data: *mut c_void,
    ) -> c_int;
    pub fn mpv_set_option_string(
        ctx: *mut mpv_handle,
        name: *const c_char,
        data: *const c_char,
    ) -> c_int;

    pub fn mpv_command(ctx: *mut mpv_handle, args: *const *const c_char) -> c_int;
    pub fn mpv_command_async(
        ctx: *mut mpv_handle,
        reply_userdata: u64,
        args: *const *const c_char,
    ) -> c_int;
    pub fn mpv_command_string(ctx: *mut mpv_handle, args: *const c_char) -> c_int;

    pub fn mpv_set_property(
        ctx: *mut mpv_handle,
        name: *const c_char,
        format: mpv_format,
        data: *mut c_void,
    ) -> c_int;
    pub fn mpv_set_property_async(
        ctx: *mut mpv_handle,
        reply_userdata: u64,
        name: *const c_char,
        format: mpv_format,
        data: *mut c_void,
    ) -> c_int;
    pub fn mpv_set_property_string(
        ctx: *mut mpv_handle,
        name: *const c_char,
        data: *const c_char,
    ) -> c_int;

    pub fn mpv_get_property(
        ctx: *mut mpv_handle,
        name: *const c_char,
        format: mpv_format,
        data: *mut c_void,
    ) -> c_int;
    pub fn mpv_get_property_string(ctx: *mut mpv_handle, name: *const c_char) -> *mut c_char;

    pub fn mpv_observe_property(
        mpv: *mut mpv_handle,
        reply_userdata: u64,
        name: *const c_char,
        format: mpv_format,
    ) -> c_int;
    pub fn mpv_unobserve_property(mpv: *mut mpv_handle, registered_reply_userdata: u64) -> c_int;

    pub fn mpv_request_log_messages(ctx: *mut mpv_handle, min_level: *const c_char) -> c_int;
    pub fn mpv_wait_event(ctx: *mut mpv_handle, timeout: c_double) -> *mut mpv_event;
    pub fn mpv_wakeup(ctx: *mut mpv_handle);
    pub fn mpv_set_wakeup_callback(ctx: *mut mpv_handle, cb: mpv_wakeup_cb, d: *mut c_void);

    pub fn mpv_render_context_create(
        res: *mut *mut mpv_render_context,
        mpv: *mut mpv_handle,
        params: *mut mpv_render_param,
    ) -> c_int;
    pub fn mpv_render_context_set_parameter(
        ctx: *mut mpv_render_context,
        param: mpv_render_param,
    ) -> c_int;
    pub fn mpv_render_context_get_info(
        ctx: *mut mpv_render_context,
        param: mpv_render_param,
    ) -> c_int;
    pub fn mpv_render_context_set_update_callback(
        ctx: *mut mpv_render_context,
        callback: mpv_render_update_fn,
        callback_ctx: *mut c_void,
    );
    pub fn mpv_render_context_update(ctx: *mut mpv_render_context) -> u64;
    pub fn mpv_render_context_render(
        ctx: *mut mpv_render_context,
        params: *mut mpv_render_param,
    ) -> c_int;
    pub fn mpv_render_context_report_swap(ctx: *mut mpv_render_context);
    pub fn mpv_render_context_free(ctx: *mut mpv_render_context);
}

pub fn error_string(err: c_int) -> String {
    unsafe {
        let p = mpv_error_string(err);
        if p.is_null() {
            format!("mpv error {err}")
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }
}

/// SAFETY: node is null or a valid mpv_node filled by mpv
pub unsafe fn node_to_json(node: *const mpv_node) -> Value {
    if node.is_null() {
        return Value::Null;
    }
    let n = unsafe { &*node };
    match n.format {
        MPV_FORMAT_STRING | MPV_FORMAT_OSD_STRING => {
            let ptr = unsafe { n.u.string };
            if ptr.is_null() {
                Value::Null
            } else {
                Value::String(unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned())
            }
        }
        MPV_FORMAT_FLAG => Value::Bool(unsafe { n.u.flag } != 0),
        MPV_FORMAT_INT64 => Value::from(unsafe { n.u.int64 }),
        MPV_FORMAT_DOUBLE => Number::from_f64(unsafe { n.u.double_ })
            .map(Value::Number)
            .unwrap_or(Value::Null),
        MPV_FORMAT_NODE_ARRAY => {
            let list_ptr = unsafe { n.u.list };
            if list_ptr.is_null() {
                return Value::Array(Vec::new());
            }
            let list = unsafe { &*list_ptr };
            let count = list.num.max(0) as usize;
            if count == 0 || list.values.is_null() {
                return Value::Array(Vec::new());
            }
            let mut arr = Vec::with_capacity(count);
            for i in 0..count {
                arr.push(unsafe { node_to_json(list.values.add(i)) });
            }
            Value::Array(arr)
        }
        MPV_FORMAT_NODE_MAP => {
            let list_ptr = unsafe { n.u.list };
            if list_ptr.is_null() {
                return Value::Object(Map::new());
            }
            let list = unsafe { &*list_ptr };
            let count = list.num.max(0) as usize;
            if count == 0 || list.values.is_null() || list.keys.is_null() {
                return Value::Object(Map::new());
            }
            let mut map = Map::with_capacity(count);
            for i in 0..count {
                let kptr = unsafe { *list.keys.add(i) };
                if kptr.is_null() {
                    continue;
                }
                let key = unsafe { CStr::from_ptr(kptr) }
                    .to_string_lossy()
                    .into_owned();
                let val = unsafe { node_to_json(list.values.add(i)) };
                map.insert(key, val);
            }
            Value::Object(map)
        }
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn node_to_json_conversions() {
        unsafe {
            assert_eq!(node_to_json(std::ptr::null()), Value::Null);

            let none_node = mpv_node {
                u: mpv_node_u { int64: 0 },
                format: MPV_FORMAT_NONE,
            };
            assert_eq!(node_to_json(&none_node), Value::Null);

            let flag_node = mpv_node {
                u: mpv_node_u { flag: 1 },
                format: MPV_FORMAT_FLAG,
            };
            assert_eq!(node_to_json(&flag_node), Value::Bool(true));

            let int_node = mpv_node {
                u: mpv_node_u { int64: -42 },
                format: MPV_FORMAT_INT64,
            };
            assert_eq!(node_to_json(&int_node), Value::from(-42i64));

            let dbl_node = mpv_node {
                u: mpv_node_u { double_: 3.5 },
                format: MPV_FORMAT_DOUBLE,
            };
            assert_eq!(node_to_json(&dbl_node), Value::from(3.5));

            let s = CString::new("video").unwrap();
            let str_node = mpv_node {
                u: mpv_node_u {
                    string: s.as_ptr() as *mut c_char,
                },
                format: MPV_FORMAT_STRING,
            };
            assert_eq!(node_to_json(&str_node), Value::String("video".into()));

            let k1 = CString::new("type").unwrap();
            let k2 = CString::new("albumart").unwrap();
            let mut vals = [
                str_node,
                mpv_node {
                    u: mpv_node_u { flag: 0 },
                    format: MPV_FORMAT_FLAG,
                },
            ];
            let mut keys = [k1.as_ptr() as *mut c_char, k2.as_ptr() as *mut c_char];
            let mut map_list = mpv_node_list {
                num: 2,
                values: vals.as_mut_ptr(),
                keys: keys.as_mut_ptr(),
            };
            let mut map_node = mpv_node {
                u: mpv_node_u {
                    list: &mut map_list,
                },
                format: MPV_FORMAT_NODE_MAP,
            };
            let mut arr_list = mpv_node_list {
                num: 1,
                values: &mut map_node,
                keys: std::ptr::null_mut(),
            };
            let arr_node = mpv_node {
                u: mpv_node_u {
                    list: &mut arr_list,
                },
                format: MPV_FORMAT_NODE_ARRAY,
            };
            let json = node_to_json(&arr_node);
            assert_eq!(
                json,
                serde_json::json!([{"type": "video", "albumart": false}])
            );
        }
    }

    #[test]
    fn mpv_api_version_and_error_string() {
        let ver = unsafe { mpv_client_api_version() };
        assert!(ver >= (2 << 16));
        assert!(!error_string(MPV_ERROR_SUCCESS).is_empty());
        assert!(!error_string(MPV_ERROR_LOADING_FAILED).is_empty());
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn abi_layout_matches_c_headers() {
        use std::mem::{align_of, offset_of, size_of};
        assert_eq!((size_of::<mpv_node>(), align_of::<mpv_node>()), (16, 8));
        assert_eq!(offset_of!(mpv_node, format), 8);

        assert_eq!(
            (size_of::<mpv_node_list>(), align_of::<mpv_node_list>()),
            (24, 8)
        );
        assert_eq!(offset_of!(mpv_node_list, values), 8);
        assert_eq!(offset_of!(mpv_node_list, keys), 16);

        assert_eq!(
            (
                size_of::<mpv_event_property>(),
                align_of::<mpv_event_property>()
            ),
            (24, 8)
        );
        assert_eq!(offset_of!(mpv_event_property, format), 8);
        assert_eq!(offset_of!(mpv_event_property, data), 16);

        assert_eq!(
            (
                size_of::<mpv_event_log_message>(),
                align_of::<mpv_event_log_message>()
            ),
            (32, 8)
        );
        assert_eq!(offset_of!(mpv_event_log_message, log_level), 24);

        assert_eq!(
            (
                size_of::<mpv_event_end_file>(),
                align_of::<mpv_event_end_file>()
            ),
            (32, 8)
        );
        assert_eq!(offset_of!(mpv_event_end_file, error), 4);
        assert_eq!(offset_of!(mpv_event_end_file, playlist_entry_id), 8);
        assert_eq!(offset_of!(mpv_event_end_file, playlist_insert_id), 16);
        assert_eq!(
            offset_of!(mpv_event_end_file, playlist_insert_num_entries),
            24
        );

        assert_eq!((size_of::<mpv_event>(), align_of::<mpv_event>()), (24, 8));
        assert_eq!(offset_of!(mpv_event, error), 4);
        assert_eq!(offset_of!(mpv_event, reply_userdata), 8);
        assert_eq!(offset_of!(mpv_event, data), 16);

        assert_eq!(
            (
                size_of::<mpv_render_param>(),
                align_of::<mpv_render_param>()
            ),
            (16, 8)
        );
        assert_eq!(offset_of!(mpv_render_param, data), 8);

        assert_eq!(
            (
                size_of::<mpv_opengl_init_params>(),
                align_of::<mpv_opengl_init_params>()
            ),
            (16, 8)
        );
        assert_eq!(offset_of!(mpv_opengl_init_params, get_proc_address_ctx), 8);

        assert_eq!(
            (size_of::<mpv_opengl_fbo>(), align_of::<mpv_opengl_fbo>()),
            (16, 4)
        );
        assert_eq!(offset_of!(mpv_opengl_fbo, w), 4);
        assert_eq!(offset_of!(mpv_opengl_fbo, h), 8);
        assert_eq!(offset_of!(mpv_opengl_fbo, internal_format), 12);
    }
}
