//! Colours. Flat surfaces told apart by fill alone: no borders, shadows or gradients.

#[derive(Clone, Copy, PartialEq)]
pub struct Rgba(pub f64, pub f64, pub f64, pub f64);

const fn hex(v: u32) -> Rgba {
    Rgba(((v >> 16) & 255) as f64 / 255.0, ((v >> 8) & 255) as f64 / 255.0, (v & 255) as f64 / 255.0, 1.0)
}
const fn alpha(c: Rgba, a: f64) -> Rgba {
    Rgba(c.0, c.1, c.2, a)
}

#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    pub dark: bool,
    /// Window and sidebar.
    pub side: Rgba,
    /// Behind web content.
    pub content: Rgba,
    /// Floating panels (command bar).
    pub panel: Rgba,
    pub fill: Rgba,
    pub hover: Rgba,
    pub active: Rgba,
    pub text: Rgba,
    pub text2: Rgba,
    pub text3: Rgba,
    pub accent: Rgba,
    pub accent_soft: Rgba,
    pub scrim: Rgba,
}

pub const LIGHT: Theme = Theme {
    dark: false,
    side: hex(0xf5f5f7),
    content: hex(0xffffff),
    panel: hex(0xffffff),
    fill: hex(0xe8e8ec),
    hover: alpha(Rgba(0.0, 0.0, 0.0, 1.0), 0.045),
    active: alpha(Rgba(0.0, 0.0, 0.0, 1.0), 0.075),
    text: hex(0x1d1d1f),
    text2: hex(0x6e6e73),
    text3: hex(0xa1a1a6),
    accent: hex(0x0078f0),
    accent_soft: alpha(hex(0x0078f0), 0.10),
    scrim: alpha(Rgba(0.0, 0.0, 0.0, 1.0), 0.18),
};

pub const DARK: Theme = Theme {
    dark: true,
    side: hex(0x232325),
    content: hex(0x1c1c1e),
    panel: hex(0x2c2c2e),
    fill: hex(0x313134),
    hover: alpha(Rgba(1.0, 1.0, 1.0, 1.0), 0.055),
    active: alpha(Rgba(1.0, 1.0, 1.0, 1.0), 0.09),
    text: hex(0xf5f5f7),
    text2: hex(0xa1a1a6),
    text3: hex(0x6e6e73),
    accent: hex(0x1f95ff),
    accent_soft: alpha(hex(0x1f95ff), 0.18),
    scrim: alpha(Rgba(0.0, 0.0, 0.0, 1.0), 0.42),
};

/// Private tabs, whatever the rest looks like.
pub const PRIVATE: Theme = Theme {
    side: hex(0x2a2440),
    panel: hex(0x352e50),
    fill: hex(0x3a3357),
    text2: hex(0xb5aed0),
    text3: hex(0x8078a0),
    accent: hex(0xa78bfa),
    accent_soft: alpha(hex(0xa78bfa), 0.20),
    ..DARK
};

/// Behind the first letter of a site that has no icon.
pub const TILE_COLORS: [u32; 8] = [0x0088fe, 0x7b5cf5, 0xe0457b, 0xf26b3a, 0xe2a400, 0x23a559, 0x0fa5a5, 0x5b6b82];

/// Which of them a host gets: the same as on Volant's own pages.
pub fn tile(host: &str) -> usize {
    host.encode_utf16().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32)) as usize % 8
}
