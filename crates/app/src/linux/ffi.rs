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

/// Bounds (x, y, width, height), and how round each corner is.
#[repr(C)]
pub struct RoundedRect {
    pub bounds: [f32; 4],
    pub corner: [[f32; 2]; 4],
}

#[repr(C)]
pub struct TypeQuery {
    pub ty: usize,
    pub name: Str,
    pub class_size: c_uint,
    pub instance_size: c_uint,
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
    pub fn g_set_prgname(name: Str);
    pub fn g_set_application_name(name: Str);

    pub fn g_object_ref_sink(o: P) -> P;
    pub fn g_object_ref(o: P) -> P;
    pub fn g_object_unref(o: P);
    pub fn g_object_new(ty: usize, first: Str, ...) -> P;
    pub fn g_object_set(o: P, first: Str, ...);
    pub fn g_signal_connect_data(o: P, signal: Str, f: *const (), data: P, destroy: P, flags: c_uint) -> c_ulong;
    pub fn g_type_name_from_instance(o: P) -> Str;
    pub fn g_type_query(ty: usize, out: *mut TypeQuery);
    pub fn g_type_register_static_simple(parent: usize, name: Str, class_size: c_uint, class_init: unsafe extern "C" fn(P, P), instance_size: c_uint, init: Option<unsafe extern "C" fn(P, P)>, flags: c_uint) -> usize;

    pub fn g_application_run(app: P, argc: c_int, argv: *const Str) -> c_int;
    pub fn g_application_quit(app: P);
    pub fn g_file_get_uri(f: P) -> *mut c_char;
    pub fn g_file_get_path(f: P) -> *mut c_char;
    pub fn g_object_get(o: P, first: Str, ...);
    pub fn g_object_set_data_full(o: P, key: Str, data: P, destroy: Option<unsafe extern "C" fn(P)>);
    pub fn g_object_get_data(o: P, key: Str) -> P;
    pub fn g_list_store_new(ty: usize) -> P;
    pub fn g_list_store_append(l: P, item: P);
    pub fn g_date_time_new_from_unix_local(t: i64) -> P;
    pub fn g_date_time_format(d: P, format: Str) -> *mut c_char;
    pub fn g_date_time_unref(d: P);
    pub fn g_settings_schema_source_get_default() -> P;
    pub fn g_settings_schema_source_lookup(s: P, id: Str, recursive: c_int) -> P;
    pub fn g_settings_new(id: Str) -> P;
    pub fn g_settings_get_string(s: P, key: Str) -> *mut c_char;
    pub fn g_app_info_launch_default_for_uri(uri: Str, ctx: P, err: *mut *mut GError) -> c_int;
    pub fn g_app_info_get_default_for_uri_scheme(scheme: Str) -> P;
    pub fn g_app_info_get_id(info: P) -> Str;
    pub fn g_app_info_set_as_default_for_type(info: P, ty: Str, err: *mut *mut GError) -> c_int;
    pub fn g_desktop_app_info_new(id: Str) -> P;
    pub fn g_file_new_for_path(path: Str) -> P;
    pub fn g_file_trash(f: P, cancel: P, err: *mut *mut GError) -> c_int;
    pub fn g_list_model_get_item(l: P, i: c_uint) -> P;
    pub fn g_socket_client_new() -> P;
    pub fn g_socket_client_set_tls(c: P, on: c_int);
    pub fn g_socket_client_set_timeout(c: P, secs: c_uint);
    pub fn g_socket_client_set_tls_validation_flags(c: P, flags: c_uint);
    pub fn g_socket_client_connect_to_host(c: P, host: Str, port: u16, cancel: P, err: *mut *mut GError) -> P;
    pub fn g_socket_connection_get_socket(c: P) -> P;
    pub fn g_socket_set_timeout(s: P, secs: c_uint);
    pub fn g_io_stream_get_input_stream(s: P) -> P;
    pub fn g_io_stream_get_output_stream(s: P) -> P;
    pub fn g_output_stream_write_all(s: P, data: *const u8, n: usize, done: *mut usize, cancel: P, err: *mut *mut GError) -> c_int;
    pub fn g_input_stream_read(s: P, buf: *mut u8, n: usize, cancel: P, err: *mut *mut GError) -> isize;
    pub fn g_memory_input_stream_new_from_bytes(b: P) -> P;
}

// GTK, GDK, GSK, Cairo
#[link(name = "gtk-4")]
#[link(name = "cairo")]
extern "C" {
    pub fn gtk_window_present(w: P);
    pub fn gtk_window_set_title(w: P, title: Str);
    pub fn gtk_window_set_default_size(w: P, width: c_int, height: c_int);
    pub fn gtk_window_set_icon_name(w: P, name: Str);
    pub fn gtk_window_set_transient_for(w: P, parent: P);
    pub fn gtk_window_fullscreen(w: P);
    pub fn gtk_window_unfullscreen(w: P);
    pub fn gtk_window_is_fullscreen(w: P) -> c_int;
    pub fn gtk_window_is_active(w: P) -> c_int;
    pub fn gtk_window_get_focus(w: P) -> P;
    pub fn gtk_window_controls_new(side: c_int) -> P;

    pub fn gtk_box_new(orientation: c_int, spacing: c_int) -> P;
    pub fn gtk_center_box_new() -> P;
    pub fn gtk_center_box_set_start_widget(b: P, w: P);
    pub fn gtk_center_box_set_center_widget(b: P, w: P);
    pub fn gtk_center_box_set_end_widget(b: P, w: P);
    pub fn gtk_box_append(b: P, child: P);
    pub fn gtk_box_prepend(b: P, child: P);
    pub fn gtk_box_remove(b: P, child: P);
    pub fn gtk_overlay_new() -> P;
    pub fn gtk_overlay_set_child(o: P, child: P);
    pub fn gtk_overlay_add_overlay(o: P, child: P);
    pub fn gtk_stack_new() -> P;
    pub fn gtk_stack_add_child(s: P, child: P) -> P;
    pub fn gtk_stack_remove(s: P, child: P);
    pub fn gtk_flow_box_new() -> P;
    pub fn gtk_flow_box_append(f: P, w: P);
    pub fn gtk_flow_box_remove_all(f: P);
    pub fn gtk_flow_box_set_max_children_per_line(f: P, n: c_uint);
    pub fn gtk_flow_box_set_homogeneous(f: P, on: c_int);
    pub fn gtk_flow_box_set_column_spacing(f: P, n: c_uint);
    pub fn gtk_flow_box_set_row_spacing(f: P, n: c_uint);
    pub fn gtk_flow_box_set_selection_mode(f: P, mode: c_int);
    pub fn gtk_flow_box_child_new() -> P;
    pub fn gtk_flow_box_child_set_child(c: P, w: P);
    pub fn gtk_widget_set_focusable(w: P, on: c_int);
    pub fn gtk_orientable_set_orientation(o: P, to: c_int);
    pub fn gtk_scrolled_window_set_propagate_natural_width(s: P, on: c_int);
    pub fn gtk_stack_get_visible_child(s: P) -> P;
    pub fn gtk_stack_set_transition_type(s: P, how: c_int);
    pub fn gtk_stack_set_transition_duration(s: P, ms: c_uint);
    pub fn gtk_stack_set_interpolate_size(s: P, on: c_int);
    pub fn gtk_stack_set_visible_child(s: P, child: P);
    pub fn gtk_stack_set_hhomogeneous(s: P, on: c_int);
    pub fn gtk_stack_set_vhomogeneous(s: P, on: c_int);
    pub fn gtk_scrolled_window_new() -> P;
    pub fn gtk_scrolled_window_set_child(s: P, child: P);
    pub fn gtk_scrolled_window_set_policy(s: P, h: c_int, v: c_int);
    pub fn gtk_scrolled_window_set_min_content_height(s: P, h: c_int);
    pub fn gtk_scrolled_window_set_max_content_height(s: P, h: c_int);
    pub fn gtk_scrolled_window_set_propagate_natural_height(s: P, on: c_int);
    pub fn gtk_scrolled_window_get_vadjustment(s: P) -> P;
    pub fn gtk_viewport_new(h: P, v: P) -> P;
    pub fn gtk_viewport_set_child(v: P, child: P);
    pub fn gtk_viewport_set_scroll_to_focus(v: P, on: c_int);
    pub fn gtk_adjustment_get_value(a: P) -> c_double;
    pub fn gtk_adjustment_get_page_size(a: P) -> c_double;
    pub fn gtk_adjustment_set_value(a: P, v: c_double);
    pub fn gtk_button_new() -> P;
    pub fn gtk_button_new_with_label(text: Str) -> P;
    pub fn gtk_button_set_label(b: P, text: Str);
    pub fn gtk_button_set_child(b: P, child: P);
    pub fn gtk_menu_button_new() -> P;
    pub fn gtk_menu_button_set_icon_name(b: P, name: Str);
    pub fn gtk_menu_button_set_popover(b: P, p: P);
    pub fn gtk_menu_button_set_direction(b: P, way: c_int);
    pub fn gtk_check_button_new() -> P;
    pub fn gtk_check_button_set_active(b: P, on: c_int);
    pub fn gtk_check_button_get_active(b: P) -> c_int;
    pub fn gtk_check_button_set_group(b: P, other: P);
    pub fn gtk_switch_set_active(s: P, on: c_int);
    pub fn gtk_switch_get_active(s: P) -> c_int;
    pub fn gtk_label_new(text: Str) -> P;
    pub fn gtk_label_set_text(l: P, text: Str);
    pub fn gtk_label_get_text(l: P) -> *const c_char;
    pub fn gtk_label_set_max_width_chars(l: P, n: c_int);
    pub fn gtk_label_set_ellipsize(l: P, mode: c_int);
    pub fn gtk_label_set_xalign(l: P, x: f32);
    pub fn gtk_label_set_wrap(l: P, on: c_int);
    pub fn gtk_label_set_justify(l: P, how: c_int);
    pub fn gtk_image_new() -> P;
    pub fn gtk_icon_theme_get_for_display(d: P) -> P;
    pub fn gtk_icon_theme_has_icon(t: P, name: Str) -> c_int;
    pub fn gtk_icon_theme_add_search_path(t: P, path: Str);
    pub fn gtk_image_new_from_icon_name(name: Str) -> P;
    pub fn gtk_image_set_from_icon_name(i: P, name: Str);
    pub fn gtk_image_set_from_paintable(i: P, paintable: P);
    pub fn gtk_image_set_pixel_size(i: P, px: c_int);
    pub fn gtk_entry_new() -> P;
    pub fn gtk_entry_set_placeholder_text(e: P, text: Str);
    pub fn gtk_entry_set_icon_from_icon_name(e: P, at: c_int, name: Str);
    pub fn gtk_search_entry_new() -> P;
    pub fn gtk_search_entry_set_placeholder_text(e: P, text: Str);
    pub fn gtk_editable_get_text(e: P) -> Str;
    pub fn gtk_editable_set_text(e: P, text: Str);
    pub fn gtk_editable_select_region(e: P, start: c_int, end: c_int);
    pub fn gtk_text_view_new() -> P;
    pub fn gtk_text_view_get_buffer(t: P) -> P;
    pub fn gtk_text_view_set_monospace(t: P, on: c_int);
    pub fn gtk_text_view_set_wrap_mode(t: P, how: c_int);
    pub fn gtk_text_buffer_set_text(b: P, text: Str, len: c_int);
    pub fn gtk_list_box_new() -> P;
    pub fn gtk_list_box_insert(l: P, row: P, at: c_int);
    pub fn gtk_list_box_row_get_index(r: P) -> c_int;
    pub fn gtk_list_box_remove(l: P, row: P);
    pub fn gtk_list_box_get_row_at_y(l: P, y: c_int) -> P;
    pub fn gtk_list_box_get_selected_row(l: P) -> P;
    pub fn gtk_list_box_select_row(l: P, row: P);
    pub fn gtk_list_box_set_selection_mode(l: P, mode: c_int);
    pub fn gtk_list_box_row_new() -> P;
    pub fn gtk_list_box_row_set_child(r: P, child: P);
    pub fn gtk_string_list_new(strings: *const Str) -> P;
    pub fn gtk_string_list_splice(l: P, at: c_uint, gone: c_uint, new: *const Str);
    pub fn g_list_model_get_n_items(l: P) -> c_uint;
    pub fn gtk_no_selection_new(model: P) -> P;
    pub fn gtk_signal_list_item_factory_new() -> P;
    pub fn gtk_list_view_new(selection: P, factory: P) -> P;
    pub fn gtk_list_view_set_single_click_activate(l: P, on: c_int);
    pub fn gtk_list_item_get_position(i: P) -> c_uint;
    pub fn gtk_list_item_set_child(i: P, child: P);
    pub fn gtk_list_item_set_activatable(i: P, on: c_int);
    pub fn gtk_list_item_set_focusable(i: P, on: c_int);
    pub fn gtk_popover_new() -> P;
    pub fn gtk_popover_set_child(p: P, child: P);
    pub fn gtk_popover_popup(p: P);
    pub fn gtk_popover_popdown(p: P);
    pub fn gtk_popover_set_has_arrow(p: P, on: c_int);
    pub fn gtk_popover_set_pointing_to(p: P, at: *const [c_int; 4]);
    pub fn gtk_popover_set_offset(p: P, x: c_int, y: c_int);
    pub fn gtk_popover_set_position(p: P, side: c_int);
    pub fn gtk_drawing_area_new() -> P;
    pub fn gtk_drawing_area_set_draw_func(a: P, f: unsafe extern "C" fn(P, P, c_int, c_int, P), data: P, destroy: Option<unsafe extern "C" fn(P)>);
    pub fn gtk_builder_new_from_string(xml: Str, len: isize) -> P;
    pub fn gtk_builder_get_object(b: P, name: Str) -> P;
    pub fn gtk_file_dialog_new() -> P;
    pub fn gtk_file_dialog_set_title(d: P, title: Str);
    pub fn gtk_file_dialog_set_filters(d: P, filters: P);
    pub fn gtk_file_dialog_open(d: P, parent: P, cancel: P, done: Ready, data: P);
    pub fn gtk_file_dialog_open_multiple(d: P, parent: P, cancel: P, done: Ready, data: P);
    pub fn gtk_file_dialog_open_multiple_finish(d: P, res: P, err: *mut *mut GError) -> P;
    pub fn gtk_file_dialog_open_finish(d: P, res: P, err: *mut *mut GError) -> P;
    pub fn gtk_file_filter_new() -> P;
    pub fn gtk_file_filter_get_type() -> usize;
    pub fn gtk_file_filter_set_name(f: P, name: Str);
    pub fn gtk_file_filter_add_suffix(f: P, suffix: Str);

    pub fn gtk_widget_set_parent(w: P, parent: P);
    pub fn gtk_widget_unparent(w: P);
    pub fn gtk_widget_add_css_class(w: P, class: Str);
    pub fn gtk_widget_has_css_class(w: P, name: *const c_char) -> c_int;
    pub fn gtk_widget_remove_css_class(w: P, class: Str);
    pub fn gtk_widget_set_size_request(w: P, width: c_int, height: c_int);
    pub fn gtk_widget_set_hexpand(w: P, on: c_int);
    pub fn gtk_widget_set_vexpand(w: P, on: c_int);
    pub fn gtk_widget_set_halign(w: P, align: c_int);
    pub fn gtk_widget_set_valign(w: P, align: c_int);
    pub fn gtk_widget_set_margin_top(w: P, n: c_int);
    pub fn gtk_widget_set_margin_bottom(w: P, n: c_int);
    pub fn gtk_widget_set_margin_start(w: P, n: c_int);
    pub fn gtk_widget_set_margin_end(w: P, n: c_int);
    pub fn gtk_widget_set_visible(w: P, on: c_int);
    pub fn gtk_widget_get_mapped(w: P) -> c_int;
    pub fn gtk_widget_set_sensitive(w: P, on: c_int);
    pub fn gtk_widget_set_can_target(w: P, on: c_int);
    pub fn gtk_widget_set_focus_on_click(w: P, on: c_int);
    pub fn gtk_widget_set_overflow(w: P, overflow: c_int);
    pub fn gtk_widget_set_tooltip_text(w: P, text: Str);
    pub fn gtk_widget_get_tooltip_text(w: P) -> Str;
    pub fn gtk_widget_get_width(w: P) -> c_int;
    pub fn gtk_widget_get_height(w: P) -> c_int;
    pub fn gtk_widget_compute_bounds(w: P, of: P, out: *mut [f32; 4]) -> c_int;
    pub fn gtk_widget_set_can_focus(w: P, on: c_int);
    pub fn gtk_widget_activate(w: P) -> c_int;
    pub fn gtk_widget_grab_focus(w: P) -> c_int;
    pub fn gtk_widget_has_focus(w: P) -> c_int;
    pub fn gtk_widget_is_ancestor(w: P, ancestor: P) -> c_int;
    pub fn gtk_widget_get_ancestor(w: P, kind: usize) -> P;
    pub fn gtk_window_get_type() -> usize;

    pub fn gtk_widget_queue_draw(w: P);
    pub fn gtk_widget_set_opacity(w: P, to: c_double);
    pub fn gtk_widget_add_controller(w: P, c: P);
    pub fn gtk_widget_get_clipboard(w: P) -> P;
    pub fn gtk_widget_get_style_context(w: P) -> P;
    pub fn gtk_widget_get_color(w: P, color: *mut Color);
    pub fn gtk_widget_error_bell(w: P);
    pub fn gtk_widget_get_first_child(w: P) -> P;
    pub fn gtk_widget_get_next_sibling(w: P) -> P;
    pub fn gtk_widget_measure(w: P, way: c_int, size: c_int, min: *mut c_int, natural: *mut c_int, a: *mut c_int, b: *mut c_int);
    pub fn gtk_widget_size_allocate(w: P, at: *const [c_int; 4], baseline: c_int);
    pub fn gtk_style_context_lookup_color(c: P, name: Str, color: *mut Color) -> c_int;
    pub fn gtk_style_context_add_provider_for_display(display: P, provider: P, priority: c_uint);
    pub fn gtk_css_provider_new() -> P;
    pub fn gtk_css_provider_load_from_data(p: P, css: Str, len: isize);
    pub fn gtk_settings_get_default() -> P;
    pub fn gtk_settings_reset_property(s: P, name: Str);
    pub fn gtk_widget_get_parent(w: P) -> P;
    pub fn gtk_widget_add_tick_callback(w: P, f: unsafe extern "C" fn(P, P, P) -> c_int, data: P, destroy: Option<unsafe extern "C" fn(P)>) -> c_uint;
    pub fn gtk_revealer_new() -> P;
    pub fn gtk_revealer_set_child(r: P, w: P);
    pub fn gtk_revealer_set_reveal_child(r: P, on: c_int);
    pub fn gtk_revealer_set_transition_duration(r: P, ms: c_uint);
    pub fn gtk_event_controller_key_new() -> P;
    pub fn gtk_event_controller_set_propagation_phase(c: P, phase: c_int);
    pub fn gtk_event_controller_get_current_event_state(c: P) -> c_uint;
    pub fn gtk_event_controller_scroll_new(flags: c_uint) -> P;
    pub fn gtk_event_controller_scroll_get_unit(c: P) -> c_int;
    pub fn gtk_event_controller_focus_new() -> P;
    pub fn gtk_editable_get_delegate(e: P) -> P;
    pub fn gtk_gesture_click_new() -> P;
    pub fn gtk_event_controller_get_widget(c: P) -> P;
    pub fn gtk_gesture_single_set_button(g: P, button: c_uint);
    pub fn gtk_gesture_single_get_current_button(g: P) -> c_uint;
    pub fn gtk_drag_source_new() -> P;
    pub fn gtk_drag_source_set_content(d: P, content: P);
    pub fn gtk_drop_target_new(ty: usize, actions: c_uint) -> P;
    pub fn gdk_content_provider_new_typed(ty: usize, ...) -> P;
    pub fn g_value_get_boxed(v: P) -> P;
    pub fn g_slist_free(l: P);
    pub fn gdk_file_list_get_type() -> usize;
    pub fn gdk_file_list_get_files(l: P) -> P;
    pub fn gdk_event_get_axis(e: P, axis: c_int, out: *mut c_double) -> c_int;
    pub fn gdk_paintable_get_intrinsic_width(p: P) -> c_int;
    pub fn gdk_paintable_get_intrinsic_height(p: P) -> c_int;
    pub fn gtk_gesture_drag_new() -> P;
    pub fn gtk_gesture_set_state(g: P, state: c_int) -> c_int;
    pub fn gtk_event_controller_motion_new() -> P;
    pub fn gtk_event_controller_get_current_event(c: P) -> P;
    pub fn gtk_password_entry_new() -> P;
    pub fn gtk_password_entry_set_show_peek_icon(e: P, on: c_int);
    pub fn gtk_label_set_selectable(l: P, on: c_int);
    pub fn gtk_button_get_child(b: P) -> P;
    pub fn gtk_flow_box_remove(f: P, w: P);
    pub fn gtk_list_box_set_activate_on_single_click(l: P, on: c_int);
    pub fn gtk_list_item_get_child(i: P) -> P;
    pub fn gtk_single_selection_new(model: P) -> P;
    pub fn gtk_single_selection_set_autoselect(s: P, on: c_int);
    pub fn gtk_single_selection_set_can_unselect(s: P, on: c_int);
    pub fn gtk_single_selection_set_selected(s: P, at: c_uint);
    pub fn gtk_single_selection_get_selected(s: P) -> c_uint;
    pub fn gtk_picture_get_paintable(p: P) -> P;
    pub fn gtk_scrolled_window_get_hadjustment(s: P) -> P;
    pub fn gtk_adjustment_get_upper(a: P) -> c_double;
    pub fn gtk_text_view_set_left_margin(t: P, px: c_int);
    pub fn gtk_text_view_set_right_margin(t: P, px: c_int);
    pub fn gtk_text_view_set_top_margin(t: P, px: c_int);
    pub fn gtk_text_view_set_bottom_margin(t: P, px: c_int);
    pub fn gtk_text_view_set_pixels_below_lines(t: P, px: c_int);
    pub fn gtk_widget_get_visible(w: P) -> c_int;
    pub fn webkit_website_policies_new_with_policies(name: Str, ...) -> P;
    pub fn gtk_widget_set_cursor_from_name(w: P, name: Str);
    pub fn g_value_get_int(v: P) -> c_int;
    pub fn gdk_display_get_default() -> P;
    pub fn gdk_keyval_to_lower(k: c_uint) -> c_uint;
    pub fn gdk_clipboard_set_text(c: P, text: Str);
    pub fn gdk_pixbuf_get_from_texture(t: P) -> P;
    pub fn gdk_texture_new_for_pixbuf(p: P) -> P;
    pub fn gdk_texture_new_from_bytes(bytes: P, err: *mut *mut GError) -> P;
    pub fn gdk_texture_get_width(t: P) -> c_int;
    pub fn gdk_texture_get_height(t: P) -> c_int;
    pub fn gdk_texture_download(t: P, data: *mut u8, stride: usize);
    pub fn gtk_picture_new() -> P;
    pub fn gtk_picture_set_paintable(p: P, paintable: P);
    pub fn gtk_picture_set_content_fit(p: P, fit: c_int);
    pub fn gtk_picture_set_can_shrink(p: P, on: c_int);

    pub fn gsk_path_builder_new() -> P;
    pub fn gsk_path_builder_move_to(b: P, x: f32, y: f32);
    pub fn gsk_path_builder_cubic_to(b: P, x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32);
    pub fn gsk_path_builder_close(b: P);
    pub fn gsk_path_builder_free_to_path(b: P) -> P;
    pub fn gtk_snapshot_append_fill(s: P, path: P, rule: c_int, color: *const Color);
    pub fn gtk_snapshot_append_color(s: P, color: *const Color, at: *const [f32; 4]);
    pub fn gtk_snapshot_push_rounded_clip(s: P, shape: *const RoundedRect);
    pub fn gtk_snapshot_pop(s: P);
    pub fn gtk_snapshot_push_mask(s: P, how: c_int);
    pub fn gdk_frame_clock_get_frame_time(clock: P) -> i64;
    pub fn gtk_snapshot_new() -> P;
    pub fn gtk_snapshot_free_to_node(s: P) -> P;
    pub fn gtk_snapshot_append_node(s: P, node: P);
    pub fn gtk_snapshot_push_opacity(s: P, seen: f64);
    pub fn gtk_snapshot_translate(s: P, by: *const [f32; 2]);
    pub fn gtk_snapshot_scale(s: P, x: f32, y: f32);
    pub fn gsk_render_node_unref(node: P);
    pub fn gtk_native_get_surface(w: P) -> P;
    pub fn gtk_native_get_surface_transform(w: P, x: *mut f64, y: *mut f64);
    pub fn gdk_popup_get_position_x(popup: P) -> c_int;
    pub fn gdk_popup_get_position_y(popup: P) -> c_int;
    pub fn gtk_overlay_remove_overlay(o: P, w: P);
    pub fn gtk_box_get_type() -> usize;
    pub fn gtk_button_get_type() -> usize;
    pub fn gtk_box_set_homogeneous(b: P, on: c_int);
    pub fn gtk_switch_get_type() -> usize;
    pub fn gsk_path_parse(svg: Str) -> P;
    pub fn gsk_path_unref(p: P);
    pub fn gsk_path_to_cairo(p: P, c: P);
    pub fn cairo_save(c: P);
    pub fn cairo_restore(c: P);
    pub fn cairo_scale(c: P, x: c_double, y: c_double);
    pub fn cairo_translate(c: P, x: c_double, y: c_double);
    pub fn cairo_set_source_rgba(c: P, r: c_double, g: c_double, b: c_double, a: c_double);
    pub fn cairo_set_fill_rule(c: P, rule: c_int);
    pub fn cairo_in_fill(c: P, x: c_double, y: c_double) -> c_int;
    pub fn cairo_new_path(c: P);
    pub fn cairo_move_to(c: P, x: c_double, y: c_double);
    pub fn cairo_line_to(c: P, x: c_double, y: c_double);
    pub fn cairo_close_path(c: P);
    pub fn cairo_clip(c: P);
    pub fn cairo_clip_extents(c: P, x1: *mut c_double, y1: *mut c_double, x2: *mut c_double, y2: *mut c_double);
    pub fn cairo_curve_to(c: P, x1: c_double, y1: c_double, x2: c_double, y2: c_double, x3: c_double, y3: c_double);
    pub fn cairo_set_line_width(c: P, w: c_double);
    pub fn cairo_set_line_cap(c: P, how: c_int);
    pub fn cairo_set_line_join(c: P, how: c_int);
    pub fn cairo_stroke(c: P);
    pub fn cairo_fill(c: P);
}

// libadwaita: GNOME's widgets and look
#[link(name = "adwaita-1")]
extern "C" {
    pub fn adw_application_new(id: Str, flags: c_uint) -> P;
    pub fn adw_application_window_new(app: P) -> P;
    pub fn adw_application_window_set_content(w: P, content: P);
    pub fn adw_application_window_add_breakpoint(w: P, b: P);
    pub fn adw_breakpoint_new(condition: P) -> P;
    pub fn adw_breakpoint_condition_parse(s: Str) -> P;
    pub fn adw_style_manager_get_default() -> P;
    pub fn adw_style_manager_get_dark(m: P) -> c_int;
    pub fn adw_style_manager_set_color_scheme(m: P, scheme: c_int);
    pub fn adw_header_bar_new() -> P;
    pub fn adw_header_bar_pack_start(h: P, w: P);
    pub fn adw_header_bar_pack_end(h: P, w: P);
    pub fn adw_header_bar_set_show_title(h: P, on: c_int);
    pub fn adw_header_bar_set_show_start_title_buttons(h: P, on: c_int);
    pub fn adw_header_bar_set_show_end_title_buttons(h: P, on: c_int);
    pub fn adw_toolbar_view_new() -> P;
    pub fn adw_toolbar_view_add_top_bar(t: P, w: P);
    pub fn adw_toolbar_view_add_bottom_bar(t: P, w: P);
    pub fn adw_toolbar_view_set_content(t: P, w: P);
    pub fn adw_overlay_split_view_new() -> P;
    pub fn adw_overlay_split_view_set_sidebar(s: P, w: P);
    pub fn adw_overlay_split_view_set_content(s: P, w: P);
    pub fn adw_overlay_split_view_set_collapsed(s: P, on: c_int);
    pub fn adw_overlay_split_view_get_collapsed(s: P) -> c_int;
    pub fn adw_overlay_split_view_set_show_sidebar(s: P, on: c_int);
    pub fn adw_overlay_split_view_get_show_sidebar(s: P) -> c_int;
    pub fn adw_overlay_split_view_set_pin_sidebar(s: P, on: c_int);
    pub fn adw_overlay_split_view_set_min_sidebar_width(s: P, w: c_double);
    pub fn adw_overlay_split_view_set_max_sidebar_width(s: P, w: c_double);
    pub fn adw_clamp_new() -> P;
    pub fn adw_clamp_set_child(c: P, child: P);
    pub fn adw_clamp_set_maximum_size(c: P, px: c_int);
    pub fn adw_clamp_set_tightening_threshold(c: P, px: c_int);
    pub fn adw_clamp_scrollable_new() -> P;
    pub fn adw_clamp_scrollable_set_child(c: P, child: P);
    pub fn adw_clamp_scrollable_set_maximum_size(c: P, px: c_int);
    pub fn adw_clamp_scrollable_set_tightening_threshold(c: P, px: c_int);
    pub fn adw_application_window_get_visible_dialog(w: P) -> P;
    pub fn adw_toast_overlay_new() -> P;
    pub fn adw_toast_overlay_set_child(o: P, child: P);
    pub fn adw_toast_overlay_add_toast(o: P, toast: P);
    pub fn adw_toast_new(title: Str) -> P;
    pub fn adw_toast_set_timeout(t: P, secs: c_uint);
    pub fn adw_toast_set_use_markup(t: P, on: c_int);
    pub fn adw_status_page_new() -> P;
    pub fn adw_status_page_set_title(s: P, t: Str);
    pub fn adw_status_page_set_description(s: P, t: Str);
    pub fn adw_status_page_set_icon_name(s: P, t: Str);
    pub fn adw_status_page_set_child(s: P, child: P);
    pub fn adw_preferences_group_new() -> P;
    pub fn adw_preferences_group_add(g: P, row: P);
    pub fn adw_preferences_group_remove(g: P, row: P);
    pub fn adw_preferences_group_set_title(g: P, t: Str);
    pub fn adw_preferences_group_set_description(g: P, t: Str);
    pub fn adw_preferences_row_set_title(r: P, t: Str);
    pub fn adw_preferences_row_set_use_markup(r: P, on: c_int);
    pub fn adw_action_row_new() -> P;
    pub fn adw_action_row_set_subtitle(r: P, t: Str);
    pub fn adw_action_row_add_prefix(r: P, w: P);
    pub fn adw_action_row_add_suffix(r: P, w: P);
    pub fn adw_action_row_set_activatable_widget(r: P, w: P);
    pub fn adw_entry_row_new() -> P;
    pub fn adw_entry_row_set_show_apply_button(r: P, on: c_int);
    pub fn adw_entry_row_add_suffix(r: P, w: P);
    pub fn adw_carousel_new() -> P;
    pub fn adw_carousel_append(c: P, w: P);
    pub fn adw_carousel_scroll_to(c: P, w: P, animate: c_int);
    pub fn adw_carousel_set_interactive(c: P, on: c_int);
    pub fn adw_carousel_get_position(c: P) -> c_double;
    pub fn adw_carousel_get_nth_page(c: P, n: c_uint) -> P;
    pub fn adw_carousel_indicator_dots_new() -> P;
    pub fn adw_carousel_indicator_dots_set_carousel(d: P, c: P);
    pub fn adw_alert_dialog_new(heading: Str, body: Str) -> P;
    pub fn adw_alert_dialog_add_response(d: P, id: Str, label: Str);
    pub fn adw_alert_dialog_set_response_appearance(d: P, id: Str, how: c_int);
    pub fn adw_alert_dialog_set_extra_child(d: P, w: P);
    pub fn adw_alert_dialog_set_response_enabled(d: P, id: Str, on: c_int);
    pub fn adw_alert_dialog_set_default_response(d: P, id: Str);
    pub fn adw_alert_dialog_set_close_response(d: P, id: Str);
    pub fn adw_dialog_present(d: P, parent: P);
    pub fn adw_about_dialog_new() -> P;
}

// WebKitGTK and JavaScriptCore
#[link(name = "webkitgtk-6.0")]
#[link(name = "javascriptcoregtk-6.0")]
extern "C" {
    pub fn webkit_web_view_get_type() -> usize;
    pub fn webkit_web_view_load_uri(v: P, uri: Str);
    pub fn webkit_web_view_load_alternate_html(v: P, html: Str, at: Str, base: Str);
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
    pub fn webkit_website_data_manager_get_favicon_database(m: P) -> P;
    pub fn webkit_favicon_database_get_favicon(d: P, page: Str, cancel: P, done: Ready, data: P);
    pub fn webkit_favicon_database_get_favicon_finish(d: P, res: P, err: *mut *mut GError) -> P;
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
    pub fn gdk_pixbuf_loader_new() -> P;
    pub fn gdk_pixbuf_loader_set_size(l: P, w: c_int, h: c_int);
    pub fn gdk_pixbuf_loader_write(l: P, data: *const u8, n: usize, err: *mut *mut GError) -> c_int;
    pub fn gdk_pixbuf_loader_close(l: P, err: *mut *mut GError) -> c_int;
    pub fn gdk_pixbuf_loader_get_pixbuf(l: P) -> P;
    pub fn gdk_pixbuf_get_option(p: P, key: Str) -> Str;
    pub fn gdk_pixbuf_apply_embedded_orientation(p: P) -> P;
    pub fn gdk_pixbuf_get_has_alpha(p: P) -> c_int;
    pub fn gdk_pixbuf_get_width(p: P) -> c_int;
    pub fn gdk_pixbuf_get_height(p: P) -> c_int;
    pub fn gdk_pixbuf_scale_simple(p: P, w: c_int, h: c_int, how: c_int) -> P;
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
pub struct Obj(P);

impl Obj {
    /// Takes over a reference that's ours.
    pub fn own(p: P) -> Obj {
        Obj(p)
    }
    /// The object itself. (The field is private as a closure that used it would
    /// take only the pointer along, and the object would be gone when it ran.)
    pub fn ptr(&self) -> P {
        self.0
    }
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

