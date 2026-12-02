//! Merging a separate alpha map into a colour map.
//!
//! Home hair keeps its coverage in a second texture (`male01_hair_spiky_a.dds`,
//! the `alphaMap` slot), while the colour map is an opaque DXT1 with a flat grey
//! fill between the hair cards. glTF takes alpha only from the base colour
//! texture, so the map has to be folded into it, or the grey fill is what shows.
//!
//! The map is a greyscale image (white solid, black gone). It is stored as DXT1,
//! whose 5-6-5 quantisation leaves the three channels very slightly unequal, so
//! the coverage is their mean.

/// Replace the alpha of an RGBA8 image with the coverage in `map` (RGBA8).
///
/// The map is sampled nearest-neighbour, so it may be a different size from the
/// colour map. Does nothing if either buffer is too short for its stated size.
pub fn apply_map(rgba: &mut [u8], width: usize, height: usize, map: &[u8], map_w: usize, map_h: usize) {
    if width == 0 || height == 0 || map_w == 0 || map_h == 0 {
        return;
    }
    if rgba.len() < width * height * 4 || map.len() < map_w * map_h * 4 {
        return;
    }
    for y in 0..height {
        let row = &map[(y * map_h / height) * map_w * 4..][..map_w * 4];
        for x in 0..width {
            let m = &row[(x * map_w / width) * 4..][..3];
            rgba[(y * width + x) * 4 + 3] = ((m[0] as u32 + m[1] as u32 + m[2] as u32) / 3) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grey(v: u8) -> [u8; 4] {
        [v, v, v, 255]
    }

    #[test]
    fn coverage_becomes_alpha_and_colour_is_untouched() {
        let mut img = vec![10, 20, 30, 255, 40, 50, 60, 255];
        let map: Vec<u8> = [grey(255), grey(0)].concat();
        apply_map(&mut img, 2, 1, &map, 2, 1);
        assert_eq!(img, vec![10, 20, 30, 255, 40, 50, 60, 0]);
    }

    #[test]
    fn unequal_channels_average() {
        // DXT1 565 rounding: (200, 202, 204) -> 202.
        let mut img = vec![0, 0, 0, 255];
        apply_map(&mut img, 1, 1, &[200, 202, 204, 255], 1, 1);
        assert_eq!(img[3], 202);
    }

    /// A smaller map stretches over the colour map: a 2x2 map with only its top
    /// left solid covers exactly the top-left quadrant of a 4x4 image.
    #[test]
    fn a_different_sized_map_is_stretched() {
        let mut img = vec![0u8; 4 * 4 * 4];
        let map: Vec<u8> = [grey(255), grey(0), grey(0), grey(0)].concat();
        apply_map(&mut img, 4, 4, &map, 2, 2);
        for y in 0..4 {
            for x in 0..4 {
                let a = img[(y * 4 + x) * 4 + 3];
                assert_eq!(a == 255, x < 2 && y < 2, "({x},{y}) alpha {a}");
            }
        }
    }

    #[test]
    fn a_short_buffer_is_left_alone() {
        let mut img = vec![1, 2, 3, 255];
        apply_map(&mut img, 2, 2, &[255; 16], 2, 2);
        assert_eq!(img, vec![1, 2, 3, 255]);
        apply_map(&mut img, 1, 1, &[255; 3], 1, 1);
        assert_eq!(img, vec![1, 2, 3, 255]);
    }
}
