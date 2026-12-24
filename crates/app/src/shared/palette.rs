//! The colours sites without an icon get, on every system.

/// Behind the first letter of a site that has no icon.
pub const TILE_COLORS: [u32; 8] = [0x0088fe, 0x7b5cf5, 0xe0457b, 0xf26b3a, 0xe2a400, 0x23a559, 0x0fa5a5, 0x5b6b82];

/// Which of them a host gets: the same as on Volant's own pages.
pub fn tile(host: &str) -> usize {
    host.encode_utf16().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32)) as usize % 8
}
