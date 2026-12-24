//! Volant's own line icons, drawn on a 16 x 16 grid in the colour of the text
//! around them. (An icon theme may lack some, or draw them another way.)

use super::ffi::*;
use std::ffi::c_int;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Stop,
    Plus,
    Close,
    Search,
    Lock,
    Warning,
    Page,
    Reader,
    ShieldOn,
    ShieldOff,
    Gear,
    Sidebar,
    Pin,
    Down,
    Up,
    Spaces,
    Key,
}

const ALL: [Icon; 20] = [
    Icon::Back, Icon::Forward, Icon::Reload, Icon::Stop, Icon::Plus, Icon::Close, Icon::Search, Icon::Lock, Icon::Warning, Icon::Page, Icon::Reader,
    Icon::ShieldOn, Icon::ShieldOff, Icon::Gear, Icon::Sidebar, Icon::Pin, Icon::Down, Icon::Up, Icon::Spaces, Icon::Key,
];

/// A widget showing `icon`, `px` wide and high.
pub fn new(icon: Icon, px: i32) -> P {
    unsafe {
        let a = gtk_drawing_area_new();
        gtk_widget_set_size_request(a, px, px);
        gtk_widget_set_halign(a, CENTER);
        gtk_widget_set_valign(a, CENTER);
        gtk_widget_set_can_target(a, 0);
        set(a, icon);
        a
    }
}

pub fn set(area: P, icon: Icon) {
    unsafe {
        gtk_drawing_area_set_draw_func(area, draw, icon as usize as P, NULL);
        gtk_widget_queue_draw(area);
    }
}

/// `GTK_ALIGN_CENTER`.
pub const CENTER: c_int = 3;

unsafe extern "C" fn draw(area: P, cr: P, w: c_int, h: c_int, data: P) {
    let mut col = Color::default();
    gtk_style_context_get_color(gtk_widget_get_style_context(area), &mut col);
    cairo_scale(cr, w as f64 / 16.0, h as f64 / 16.0);
    cairo_set_source_rgba(cr, col.r as f64, col.g as f64, col.b as f64, col.a as f64);
    cairo_set_line_width(cr, 1.5);
    cairo_set_line_cap(cr, 1);
    cairo_set_line_join(cr, 1);
    let line = |pts: &[(f64, f64)]| {
        for (i, &(x, y)) in pts.iter().enumerate() {
            if i == 0 { cairo_move_to(cr, x, y) } else { cairo_line_to(cr, x, y) }
        }
    };
    let ring = |x: f64, y: f64, r: f64| {
        cairo_new_sub_path(cr);
        cairo_arc(cr, x, y, r, 0.0, std::f64::consts::TAU);
    };
    let round_rect = |x: f64, y: f64, w: f64, h: f64, r: f64| {
        use std::f64::consts::FRAC_PI_2 as Q;
        cairo_new_sub_path(cr);
        cairo_arc(cr, x + w - r, y + r, r, -Q, 0.0);
        cairo_arc(cr, x + w - r, y + h - r, r, 0.0, Q);
        cairo_arc(cr, x + r, y + h - r, r, Q, 2.0 * Q);
        cairo_arc(cr, x + r, y + r, r, 2.0 * Q, 3.0 * Q);
        cairo_close_path(cr);
    };
    let shield = || {
        cairo_move_to(cr, 8.0, 1.8);
        cairo_line_to(cr, 13.0, 3.6);
        cairo_line_to(cr, 13.0, 7.6);
        cairo_curve_to(cr, 13.0, 10.8, 10.9, 13.0, 8.0, 14.2);
        cairo_curve_to(cr, 5.1, 13.0, 3.0, 10.8, 3.0, 7.6);
        cairo_line_to(cr, 3.0, 3.6);
        cairo_close_path(cr);
    };
    match ALL.get(data as usize).copied().unwrap_or(Icon::Page) {
        Icon::Back => line(&[(9.8, 3.4), (5.2, 8.0), (9.8, 12.6)]),
        Icon::Forward => line(&[(6.2, 3.4), (10.8, 8.0), (6.2, 12.6)]),
        Icon::Up => line(&[(3.4, 10.0), (8.0, 5.4), (12.6, 10.0)]),
        Icon::Down => line(&[(3.4, 6.0), (8.0, 10.6), (12.6, 6.0)]),
        Icon::Reload => {
            cairo_arc(cr, 8.0, 8.4, 4.9, -0.95, 4.5);
            line(&[(8.4, 1.4), (11.0, 4.4), (7.6, 6.0)]);
        }
        Icon::Stop | Icon::Close => {
            line(&[(4.2, 4.2), (11.8, 11.8)]);
            line(&[(11.8, 4.2), (4.2, 11.8)]);
        }
        Icon::Plus => {
            line(&[(8.0, 3.2), (8.0, 12.8)]);
            line(&[(3.2, 8.0), (12.8, 8.0)]);
        }
        Icon::Search => {
            ring(7.0, 7.0, 4.3);
            line(&[(10.2, 10.2), (13.6, 13.6)]);
        }
        Icon::Lock => {
            cairo_new_sub_path(cr);
            cairo_arc(cr, 8.0, 5.4, 2.5, std::f64::consts::PI, 0.0);
            cairo_line_to(cr, 10.5, 7.2);
            line(&[(5.5, 5.4), (5.5, 7.2)]);
            cairo_stroke(cr);
            round_rect(3.4, 7.0, 9.2, 6.8, 1.8);
            cairo_fill(cr);
        }
        Icon::Warning => {
            line(&[(8.0, 2.4), (14.2, 13.2), (1.8, 13.2)]);
            cairo_close_path(cr);
            line(&[(8.0, 6.4), (8.0, 9.4)]);
            line(&[(8.0, 11.3), (8.0, 11.35)]);
        }
        Icon::Page => {
            round_rect(3.4, 1.9, 9.2, 12.2, 2.0);
        }
        Icon::Reader => {
            for (y, x) in [(4.0, 13.2), (7.0, 13.2), (10.0, 13.2), (13.0, 9.0)] {
                line(&[(2.8, y - 0.4), (x, y - 0.4)]);
            }
        }
        Icon::ShieldOn => {
            shield();
            cairo_stroke(cr);
            line(&[(5.6, 7.9), (7.3, 9.6), (10.5, 6.2)]);
        }
        Icon::ShieldOff => {
            shield();
            cairo_stroke(cr);
            line(&[(6.1, 6.1), (9.9, 9.9)]);
            line(&[(9.9, 6.1), (6.1, 9.9)]);
        }
        Icon::Gear => {
            ring(8.0, 8.0, 2.1);
            ring(8.0, 8.0, 4.7);
            for i in 0..8 {
                let a = i as f64 * std::f64::consts::FRAC_PI_4;
                line(&[(8.0 + 5.2 * a.cos(), 8.0 + 5.2 * a.sin()), (8.0 + 6.4 * a.cos(), 8.0 + 6.4 * a.sin())]);
            }
        }
        Icon::Sidebar => {
            round_rect(1.8, 2.8, 12.4, 10.4, 2.4);
            line(&[(6.2, 2.8), (6.2, 13.2)]);
        }
        Icon::Key => {
            ring(5.2, 8.0, 2.9);
            line(&[(8.1, 8.0), (14.0, 8.0), (14.0, 10.6)]);
            line(&[(11.4, 8.0), (11.4, 10.0)]);
        }
        Icon::Spaces => {
            round_rect(2.2, 5.4, 8.4, 8.4, 2.0);
            line(&[(6.2, 2.4), (11.6, 2.4)]);
            cairo_arc(cr, 11.6, 4.4, 2.0, -std::f64::consts::FRAC_PI_2, 0.0);
            line(&[(13.6, 4.4), (13.6, 9.8)]);
        }
        Icon::Pin => {
            ring(8.0, 5.8, 3.0);
            cairo_fill(cr);
            line(&[(8.0, 8.0), (8.0, 14.0)]);
        }
    }
    cairo_stroke(cr);
}
