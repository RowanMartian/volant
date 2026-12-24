//! The C calls Volant makes: GTK, WebKitGTK, libsoup and GLib, written out by
//! hand (no binding crates). Objects are plain pointers; [`Obj`] owns one.

#![allow(clippy::too_many_arguments)]

use std::ffi::{c_char, c_double, c_int, c_uint, c_ulong, c_void, CStr, CString};

pub type P = *mut c_void;
pub type Str = *const c_char;
/// A `GAsyncReadyCallback`.
pub type Ready = unsafe extern "C" fn(source: P, result: P, data: P);

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

#[repr(C)]
pub struct GError {
    pub domain: u32,
    pub code: c_int,
    pub message: Str,
}

extern "C" {
    /// glibc: hands freed memory back to the system.
    pub fn malloc_trim(keep: usize) -> c_int;
}

// GLib, GObject, GIO
#[link(name = "glib-2.0")]
#[link(name = "gobject-2.0")]
#[link(name = "gio-2.0")]
extern "C" {
    pub fn g_free(p: P);
    pub fn g_error_free(e: *mut GError);
    pub fn g_quark_to_string(q: u32) -> Str;
    pub fn g_idle_add_full(priority: c_int, f: unsafe extern "C" fn(P) -> c_int, data: P, destroy: Option<unsafe extern "C" fn(P)>) -> c_uint;
    pub fn g_timeout_add_full(priority: c_int, ms: c_uint, f: unsafe extern "C" fn(P) -> c_int, data: P, destroy: Option<unsafe extern "C" fn(P)>) -> c_uint;
    pub fn g_bytes_new(data: *const u8, len: usize) -> P;
    pub fn g_bytes_unref(b: P);
    pub fn g_bytes_get_data(b: P, len: *mut usize) -> *const u8;
    pub fn g_variant_new_string(s: Str) -> P;
    pub fn g_variant_new_tuple(children: *const P, n: usize) -> P;
    pub fn g_variant_get_child_value(v: P, i: usize) -> P;
    pub fn g_variant_get_variant(v: P) -> P;
    pub fn g_variant_get_string(v: P, len: *mut usize) -> Str;
    pub fn g_variant_get_uint32(v: P) -> u32;
    pub fn g_variant_is_of_type(v: P, ty: Str) -> c_int;
    pub fn g_variant_unref(v: P);
    pub fn g_set_prgname(name: Str);
    pub fn g_set_application_name(name: Str);

    pub fn g_object_ref_sink(o: P) -> P;
    pub fn g_object_ref(o: P) -> P;
    pub fn g_object_unref(o: P);
    pub fn g_object_new(ty: usize, first: Str, ...) -> P;
    pub fn g_object_set(o: P, first: Str, ...);
    pub fn g_signal_connect_data(o: P, signal: Str, f: *const (), data: P, destroy: P, flags: c_uint) -> c_ulong;
    pub fn g_type_name_from_instance(o: P) -> Str;

    pub fn g_application_run(app: P, argc: c_int, argv: *const Str) -> c_int;
    pub fn g_application_quit(app: P);
    pub fn g_file_get_uri(f: P) -> *mut c_char;
    pub fn g_app_info_launch_default_for_uri(uri: Str, ctx: P, err: *mut *mut GError) -> c_int;
    pub fn g_app_info_get_default_for_uri_scheme(scheme: Str) -> P;
    pub fn g_app_info_get_id(info: P) -> Str;
    pub fn g_app_info_set_as_default_for_type(info: P, ty: Str, err: *mut *mut GError) -> c_int;
    pub fn g_desktop_app_info_new(id: Str) -> P;
    pub fn g_input_stream_read(s: P, buf: *mut u8, n: usize, cancel: P, err: *mut *mut GError) -> isize;
    pub fn g_memory_input_stream_new_from_bytes(b: P) -> P;
    pub fn g_bus_get(kind: c_int, cancel: P, done: Ready, data: P);
    pub fn g_bus_get_finish(res: P, err: *mut *mut GError) -> P;
    pub fn g_dbus_connection_call(c: P, name: Str, path: Str, iface: Str, method: Str, args: P, reply: P, flags: c_int, ms: c_int, cancel: P, done: Ready, data: P);
    pub fn g_dbus_connection_call_finish(c: P, res: P, err: *mut *mut GError) -> P;
    pub fn g_dbus_connection_signal_subscribe(
        c: P, sender: Str, iface: Str, member: Str, path: Str, arg0: Str, flags: c_int,
        f: unsafe extern "C" fn(P, Str, Str, Str, Str, P, P), data: P, destroy: P,
    ) -> c_uint;
}

// GTK, GDK, Pango, Cairo
#[link(name = "gtk-4")]
#[link(name = "cairo")]
extern "C" {
    pub fn gtk_application_new(id: Str, flags: c_uint) -> P;
    pub fn gtk_application_window_new(app: P) -> P;
    pub fn gtk_window_present(w: P);
    pub fn gtk_window_set_title(w: P, title: Str);
    pub fn gtk_window_set_default_size(w: P, width: c_int, height: c_int);
    pub fn gtk_window_set_child(w: P, child: P);
    pub fn gtk_window_set_titlebar(w: P, bar: P);
    pub fn gtk_window_set_icon_name(w: P, name: Str);
    pub fn gtk_window_fullscreen(w: P);
    pub fn gtk_window_unfullscreen(w: P);
    pub fn gtk_window_is_fullscreen(w: P) -> c_int;
    pub fn gtk_window_get_focus(w: P) -> P;
    pub fn gtk_window_handle_new() -> P;
    pub fn gtk_window_handle_set_child(h: P, child: P);
    pub fn gtk_window_controls_new(side: c_int) -> P;

    pub fn gtk_box_new(orientation: c_int, spacing: c_int) -> P;
    pub fn gtk_box_append(b: P, child: P);
    pub fn gtk_box_remove(b: P, child: P);
    pub fn gtk_overlay_new() -> P;
    pub fn gtk_overlay_set_child(o: P, child: P);
    pub fn gtk_overlay_add_overlay(o: P, child: P);
    pub fn gtk_stack_new() -> P;
    pub fn gtk_stack_add_child(s: P, child: P) -> P;
    pub fn gtk_stack_remove(s: P, child: P);
    pub fn gtk_stack_set_visible_child(s: P, child: P);
    pub fn gtk_scrolled_window_new() -> P;
    pub fn gtk_scrolled_window_set_child(s: P, child: P);
    pub fn gtk_scrolled_window_set_policy(s: P, h: c_int, v: c_int);
    pub fn gtk_viewport_new(h: P, v: P) -> P;
    pub fn gtk_viewport_set_child(v: P, child: P);
    pub fn gtk_viewport_set_scroll_to_focus(v: P, on: c_int);
    pub fn gtk_scrolled_window_get_vadjustment(s: P) -> P;
    pub fn gtk_adjustment_get_value(a: P) -> c_double;
    pub fn gtk_adjustment_get_page_size(a: P) -> c_double;
    pub fn gtk_adjustment_set_value(a: P, v: c_double);
    pub fn gtk_button_new() -> P;
    pub fn gtk_button_set_child(b: P, child: P);
    pub fn gtk_label_new(text: Str) -> P;
    pub fn gtk_label_set_text(l: P, text: Str);
    pub fn gtk_label_set_max_width_chars(l: P, n: c_int);
    pub fn gtk_label_set_ellipsize(l: P, mode: c_int);
    pub fn gtk_label_set_xalign(l: P, x: f32);
    pub fn gtk_image_new() -> P;
    pub fn gtk_image_set_from_paintable(i: P, paintable: P);
    pub fn gtk_image_set_pixel_size(i: P, px: c_int);
    pub fn gtk_entry_new() -> P;
    pub fn gtk_entry_set_placeholder_text(e: P, text: Str);
    pub fn gtk_editable_get_text(e: P) -> Str;
    pub fn gtk_editable_set_text(e: P, text: Str);
    pub fn gtk_editable_select_region(e: P, start: c_int, end: c_int);
    pub fn gtk_popover_new() -> P;
    pub fn gtk_popover_set_child(p: P, child: P);
    pub fn gtk_popover_popup(p: P);
    pub fn gtk_popover_popdown(p: P);
    pub fn gtk_popover_set_has_arrow(p: P, on: c_int);
    pub fn gtk_popover_set_position(p: P, side: c_int);
    pub fn gtk_drawing_area_new() -> P;
    pub fn gtk_drawing_area_set_draw_func(a: P, f: unsafe extern "C" fn(P, P, c_int, c_int, P), data: P, destroy: P);

    pub fn gtk_widget_set_parent(w: P, parent: P);
    pub fn gtk_widget_unparent(w: P);
    pub fn gtk_widget_get_parent(w: P) -> P;
    pub fn gtk_widget_add_css_class(w: P, class: Str);
    pub fn gtk_widget_remove_css_class(w: P, class: Str);
    pub fn gtk_widget_set_size_request(w: P, width: c_int, height: c_int);
    pub fn gtk_widget_set_hexpand(w: P, on: c_int);
    pub fn gtk_widget_set_vexpand(w: P, on: c_int);
    pub fn gtk_widget_set_halign(w: P, align: c_int);
    pub fn gtk_widget_set_valign(w: P, align: c_int);
    pub fn gtk_widget_set_visible(w: P, on: c_int);
    pub fn gtk_widget_set_sensitive(w: P, on: c_int);
    pub fn gtk_widget_set_can_target(w: P, on: c_int);
    pub fn gtk_widget_set_focus_on_click(w: P, on: c_int);
    pub fn gtk_widget_set_overflow(w: P, overflow: c_int);
    pub fn gtk_widget_set_tooltip_text(w: P, text: Str);
    pub fn gtk_widget_get_width(w: P) -> c_int;
    pub fn gtk_widget_grab_focus(w: P) -> c_int;
    pub fn gtk_widget_is_ancestor(w: P, ancestor: P) -> c_int;
    pub fn gtk_widget_queue_draw(w: P);
    pub fn gtk_widget_add_controller(w: P, c: P);
    pub fn gtk_widget_get_clipboard(w: P) -> P;
    pub fn gtk_widget_get_style_context(w: P) -> P;
    pub fn gtk_widget_error_bell(w: P);
    pub fn gtk_style_context_get_color(c: P, color: *mut Color);
    pub fn gtk_style_context_add_provider_for_display(display: P, provider: P, priority: c_uint);
    pub fn gtk_css_provider_new() -> P;
    pub fn gtk_css_provider_load_from_data(p: P, css: Str, len: isize);
    pub fn gtk_settings_get_default() -> P;
    pub fn gtk_event_controller_key_new() -> P;
    pub fn gtk_event_controller_set_propagation_phase(c: P, phase: c_int);
    pub fn gtk_gesture_click_new() -> P;
    pub fn gtk_gesture_single_set_button(g: P, button: c_uint);
    pub fn gtk_gesture_single_get_current_button(g: P) -> c_uint;
    pub fn gdk_display_get_default() -> P;
    pub fn gdk_keyval_to_lower(k: c_uint) -> c_uint;
    pub fn gdk_clipboard_set_text(c: P, text: Str);
    pub fn gdk_pixbuf_get_from_texture(t: P) -> P;
    pub fn gtk_picture_new() -> P;
    pub fn gtk_picture_set_paintable(p: P, paintable: P);
    pub fn gtk_picture_set_content_fit(p: P, fit: c_int);
    pub fn gtk_picture_set_can_shrink(p: P, on: c_int);
    pub fn gtk_widget_get_height(w: P) -> c_int;
    pub fn gtk_widget_measure(w: P, way: c_int, size: c_int, min: *mut c_int, natural: *mut c_int, a: *mut c_int, b: *mut c_int);
    pub fn gtk_widget_size_allocate(w: P, at: *const [c_int; 4], baseline: c_int);
    pub fn gtk_event_controller_scroll_new(flags: c_uint) -> P;
    pub fn gdk_texture_new_from_bytes(bytes: P, err: *mut *mut GError) -> P;

    pub fn cairo_scale(c: P, x: c_double, y: c_double);
    pub fn cairo_set_source_rgba(c: P, r: c_double, g: c_double, b: c_double, a: c_double);
    pub fn cairo_set_line_width(c: P, w: c_double);
    pub fn cairo_set_line_cap(c: P, cap: c_int);
    pub fn cairo_set_line_join(c: P, join: c_int);
    pub fn cairo_move_to(c: P, x: c_double, y: c_double);
    pub fn cairo_line_to(c: P, x: c_double, y: c_double);
    pub fn cairo_curve_to(c: P, a: c_double, b: c_double, x: c_double, y: c_double, u: c_double, v: c_double);
    pub fn cairo_new_sub_path(c: P);
    pub fn cairo_arc(c: P, x: c_double, y: c_double, r: c_double, from: c_double, to: c_double);
    pub fn cairo_close_path(c: P);
    pub fn cairo_stroke(c: P);
    pub fn cairo_fill(c: P);
}

// WebKitGTK and JavaScriptCore
#[link(name = "webkitgtk-6.0")]
#[link(name = "javascriptcoregtk-6.0")]
extern "C" {
    pub fn webkit_web_view_get_type() -> usize;
    pub fn webkit_web_view_load_uri(v: P, uri: Str);
    pub fn webkit_web_view_load_html(v: P, html: Str, base: Str);
    pub fn webkit_web_view_get_uri(v: P) -> Str;
    pub fn webkit_web_view_get_title(v: P) -> Str;
    pub fn webkit_web_view_get_favicon(v: P) -> P;
    pub fn webkit_web_view_is_loading(v: P) -> c_int;
    pub fn webkit_web_view_get_estimated_load_progress(v: P) -> c_double;
    pub fn webkit_web_view_can_go_back(v: P) -> c_int;
    pub fn webkit_web_view_can_go_forward(v: P) -> c_int;
    pub fn webkit_web_view_go_back(v: P);
    pub fn webkit_web_view_go_forward(v: P);
    pub fn webkit_web_view_reload(v: P);
    pub fn webkit_web_view_reload_bypass_cache(v: P);
    pub fn webkit_web_view_stop_loading(v: P);
    pub fn webkit_web_view_get_zoom_level(v: P) -> c_double;
    pub fn webkit_web_view_set_zoom_level(v: P, z: c_double);
    pub fn webkit_web_view_set_settings(v: P, s: P);
    pub fn webkit_web_view_set_background_color(v: P, c: *const Color);
    pub fn webkit_web_view_get_find_controller(v: P) -> P;
    pub fn webkit_web_view_get_session_state(v: P) -> P;
    pub fn webkit_web_view_restore_session_state(v: P, s: P);
    pub fn webkit_web_view_session_state_new(bytes: P) -> P;
    pub fn webkit_web_view_session_state_serialize(s: P) -> P;
    pub fn webkit_web_view_session_state_unref(s: P);
    pub fn webkit_web_view_get_back_forward_list(v: P) -> P;
    pub fn webkit_back_forward_list_get_current_item(l: P) -> P;
    pub fn webkit_web_view_go_to_back_forward_list_item(v: P, item: P);
    pub fn webkit_web_view_get_snapshot(v: P, region: c_int, options: c_int, cancel: P, done: Ready, data: P);
    pub fn webkit_web_view_get_snapshot_finish(v: P, res: P, err: *mut *mut GError) -> P;
    pub fn webkit_web_view_terminate_web_process(v: P);
    pub fn webkit_web_view_set_is_muted(v: P, muted: c_int);
    pub fn webkit_web_view_is_playing_audio(v: P) -> c_int;
    pub fn webkit_web_view_get_is_muted(v: P) -> c_int;
    pub fn webkit_web_view_get_camera_capture_state(v: P) -> c_int;
    pub fn webkit_web_view_get_microphone_capture_state(v: P) -> c_int;
    pub fn webkit_web_view_get_display_capture_state(v: P) -> c_int;
    pub fn webkit_web_view_get_inspector(v: P) -> P;
    pub fn webkit_web_view_evaluate_javascript(v: P, js: Str, len: isize, world: Str, source: Str, cancel: P, done: Option<Ready>, data: P);
    pub fn webkit_web_view_evaluate_javascript_finish(v: P, res: P, err: *mut *mut GError) -> P;
    pub fn webkit_web_inspector_show(i: P);
    pub fn webkit_find_controller_search(f: P, text: Str, options: c_uint, max: c_uint);
    pub fn webkit_find_controller_search_next(f: P);
    pub fn webkit_find_controller_search_previous(f: P);
    pub fn webkit_find_controller_search_finish(f: P);
    pub fn webkit_print_operation_new(v: P) -> P;
    pub fn webkit_print_operation_run_dialog(p: P, parent: P) -> c_int;
    pub fn jsc_value_to_string(v: P) -> *mut c_char;

    pub fn webkit_web_context_get_default() -> P;
    pub fn webkit_web_context_register_uri_scheme(c: P, scheme: Str, f: unsafe extern "C" fn(P, P), data: P, destroy: P);
    pub fn webkit_uri_scheme_request_get_uri(r: P) -> Str;
    pub fn webkit_uri_scheme_request_get_web_view(r: P) -> P;
    pub fn webkit_uri_scheme_request_finish(r: P, stream: P, len: i64, mime: Str);

    pub fn webkit_network_session_new(data: Str, cache: Str) -> P;
    pub fn webkit_network_session_new_ephemeral() -> P;
    pub fn webkit_network_session_get_website_data_manager(s: P) -> P;
    pub fn webkit_network_session_get_cookie_manager(s: P) -> P;
    pub fn webkit_network_session_set_itp_enabled(s: P, on: c_int);
    pub fn webkit_cookie_manager_set_persistent_storage(c: P, file: Str, kind: c_int);
    pub fn webkit_website_data_manager_set_favicons_enabled(m: P, on: c_int);
    pub fn webkit_website_data_manager_clear(m: P, types: c_uint, span: i64, cancel: P, done: Option<Ready>, data: P);

    pub fn webkit_settings_new() -> P;
    pub fn webkit_settings_get_all_features() -> P;
    pub fn webkit_settings_set_feature_enabled(s: P, feature: P, on: c_int);
    pub fn webkit_feature_list_get_length(l: P) -> usize;
    pub fn webkit_feature_list_get(l: P, i: usize) -> P;
    pub fn webkit_feature_list_unref(l: P);
    pub fn webkit_feature_get_identifier(f: P) -> Str;

    pub fn webkit_user_content_manager_new() -> P;
    pub fn webkit_user_content_manager_register_script_message_handler(m: P, name: Str, world: Str) -> c_int;
    pub fn webkit_user_content_manager_unregister_script_message_handler(m: P, name: Str, world: Str);
    pub fn webkit_user_content_manager_add_script(m: P, s: P);
    pub fn webkit_user_content_manager_remove_all_scripts(m: P);
    pub fn webkit_user_content_manager_add_filter(m: P, f: P);
    pub fn webkit_user_content_manager_remove_all_filters(m: P);
    pub fn webkit_user_script_new(src: Str, frames: c_int, time: c_int, allow: P, block: P) -> P;
    pub fn webkit_user_script_new_for_world(src: Str, frames: c_int, time: c_int, world: Str, allow: P, block: P) -> P;
    pub fn webkit_user_script_unref(s: P);
    pub fn webkit_user_content_filter_store_new(path: Str) -> P;
    pub fn webkit_user_content_filter_store_save(s: P, id: Str, source: P, cancel: P, done: Ready, data: P);
    pub fn webkit_user_content_filter_store_save_finish(s: P, res: P, err: *mut *mut GError) -> P;
    pub fn webkit_user_content_filter_store_load(s: P, id: Str, cancel: P, done: Ready, data: P);
    pub fn webkit_user_content_filter_store_load_finish(s: P, res: P, err: *mut *mut GError) -> P;
    pub fn webkit_user_content_filter_store_remove(s: P, id: Str, cancel: P, done: Ready, data: P);
    pub fn webkit_user_content_filter_store_fetch_identifiers(s: P, cancel: P, done: Ready, data: P);
    pub fn webkit_user_content_filter_store_fetch_identifiers_finish(s: P, res: P) -> *mut *mut c_char;
    pub fn webkit_user_content_filter_ref(f: P) -> P;
    pub fn webkit_user_content_filter_unref(f: P);

    pub fn webkit_policy_decision_use(d: P);
    pub fn webkit_policy_decision_ignore(d: P);
    pub fn webkit_policy_decision_download(d: P);
    pub fn webkit_navigation_policy_decision_get_navigation_action(d: P) -> P;
    pub fn webkit_navigation_action_get_navigation_type(a: P) -> c_int;
    pub fn webkit_navigation_action_get_mouse_button(a: P) -> c_uint;
    pub fn webkit_navigation_action_get_modifiers(a: P) -> c_uint;
    pub fn webkit_navigation_action_get_request(a: P) -> P;
    pub fn webkit_navigation_action_is_user_gesture(a: P) -> c_int;
    pub fn webkit_uri_request_get_uri(r: P) -> Str;
    pub fn webkit_response_policy_decision_get_response(d: P) -> P;
    pub fn webkit_response_policy_decision_is_mime_type_supported(d: P) -> c_int;
    pub fn webkit_response_policy_decision_is_main_frame_main_resource(d: P) -> c_int;
    pub fn webkit_uri_response_get_uri(r: P) -> Str;
    pub fn webkit_uri_response_get_status_code(r: P) -> c_uint;
    pub fn webkit_uri_response_get_http_headers(r: P) -> P;
    pub fn webkit_permission_request_allow(r: P);
    pub fn webkit_permission_request_deny(r: P);

    pub fn webkit_download_set_destination(d: P, path: Str);
    pub fn webkit_download_get_estimated_progress(d: P) -> c_double;
}

#[link(name = "gdk_pixbuf-2.0")]
extern "C" {
    pub fn gdk_pixbuf_save_to_buffer(p: P, out: *mut *mut u8, len: *mut usize, kind: Str, err: *mut *mut GError, ...) -> c_int;
}

// libsoup: the system's HTTP client
#[link(name = "soup-3.0")]
extern "C" {
    pub fn soup_session_new() -> P;
    pub fn soup_session_set_timeout(s: P, secs: c_uint);
    pub fn soup_session_set_user_agent(s: P, ua: Str);
    pub fn soup_session_send(s: P, m: P, cancel: P, err: *mut *mut GError) -> P;
    pub fn soup_message_new(method: Str, uri: Str) -> P;
    pub fn soup_message_get_status(m: P) -> c_uint;
    pub fn soup_message_get_request_headers(m: P) -> P;
    pub fn soup_message_get_response_headers(m: P) -> P;
    pub fn soup_message_headers_append(h: P, name: Str, value: Str);
    pub fn soup_message_headers_get_one(h: P, name: Str) -> Str;
    pub fn soup_message_headers_foreach(h: P, f: unsafe extern "C" fn(Str, Str, P), data: P);
}

pub const NULL: P = std::ptr::null_mut();
pub const NONE: Str = std::ptr::null();

/// A C string that lives as long as the call it's passed to.
pub fn c(s: &str) -> CString {
    CString::new(s).unwrap_or_else(|_| CString::new(s.replace('\0', "")).unwrap_or_default())
}

/// Copies a C string (`""` for null).
pub unsafe fn text(s: Str) -> String {
    if s.is_null() {
        String::new()
    } else {
        CStr::from_ptr(s).to_string_lossy().into_owned()
    }
}

/// Copies a C string we were given to keep, and frees it.
pub unsafe fn take_text(s: *mut c_char) -> String {
    let t = text(s);
    g_free(s as P);
    t
}

/// The message of an error we were given, freed. `(domain, code, message)`.
pub unsafe fn take_error(e: *mut GError) -> (String, i32, String) {
    if e.is_null() {
        return (String::new(), 0, "unknown error".into());
    }
    let r = (text(g_quark_to_string((*e).domain)), (*e).code, text((*e).message));
    g_error_free(e);
    r
}

/// A strong reference to a GObject.
#[derive(PartialEq, Eq, Debug)]
pub struct Obj(pub P);

impl Obj {
    /// Keeps an object someone else owns (or a new widget nobody does yet).
    pub fn keep(p: P) -> Obj {
        Obj(unsafe { g_object_ref_sink(p) })
    }
    /// Takes over a reference we were given.
    pub fn take(p: P) -> Option<Obj> {
        (!p.is_null()).then(|| Obj(p))
    }
}
impl Clone for Obj {
    fn clone(&self) -> Obj {
        Obj(unsafe { g_object_ref(self.0) })
    }
}
impl Drop for Obj {
    fn drop(&mut self) {
        unsafe { g_object_unref(self.0) }
    }
}

/// Calls `f` when `signal` fires on `o`, with `data` as its last argument.
pub fn on(o: P, signal: &str, f: *const (), data: u64) {
    unsafe { g_signal_connect_data(o, c(signal).as_ptr(), f, data as usize as P, NULL, 0) };
}

