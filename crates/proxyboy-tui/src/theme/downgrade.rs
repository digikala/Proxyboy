//! The 256-colour fallback of ARCHITECTURE.md D8: a true colour mapped to the nearest
//! of the xterm palette's 6x6x6 cube (16–231) and 24 greys (232–255). The first sixteen
//! are left out: terminals paint them from their own scheme, so they would not be the
//! theme's colours.

/// The levels of the colour cube, as xterm places them.
const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];

fn distance(a: (u8, u8, u8), b: (u8, u8, u8)) -> u32 {
    let d = |x: u8, y: u8| {
        let diff = i32::from(x) - i32::from(y);
        (diff * diff) as u32
    };
    d(a.0, b.0) + d(a.1, b.1) + d(a.2, b.2)
}

fn cube_level(value: u8) -> usize {
    CUBE.iter()
        .enumerate()
        .min_by_key(|(_, level)| distance((value, 0, 0), (**level, 0, 0)))
        .map(|(i, _)| i)
        .unwrap_or(0)
}

/// The index (16–255) whose colour is closest to `(r, g, b)`.
pub fn nearest_indexed(r: u8, g: u8, b: u8) -> u8 {
    let (ri, gi, bi) = (cube_level(r), cube_level(g), cube_level(b));
    let cube_index = 16 + 36 * ri + 6 * gi + bi;
    let cube_color = (CUBE[ri], CUBE[gi], CUBE[bi]);
    let cube_distance = distance((r, g, b), cube_color);

    // The greys run 8, 18, 28 … 238.
    let average = (u32::from(r) + u32::from(g) + u32::from(b)) / 3;
    let grey_index = ((average.saturating_sub(3)) / 10).min(23) as usize;
    let grey_level = (8 + 10 * grey_index) as u8;
    let grey_distance = distance((r, g, b), (grey_level, grey_level, grey_level));

    if grey_distance < cube_distance {
        (232 + grey_index) as u8
    } else {
        cube_index as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_corners_of_the_cube() {
        assert_eq!(nearest_indexed(0, 0, 0), 16);
        assert_eq!(nearest_indexed(255, 255, 255), 231);
        assert_eq!(nearest_indexed(255, 0, 0), 196);
        assert_eq!(nearest_indexed(0, 255, 0), 46);
        assert_eq!(nearest_indexed(0, 0, 255), 21);
    }

    #[test]
    fn greys_land_on_the_grey_ramp() {
        // #808080 is nearer grey 244 (0x80 = 128) than any cube colour.
        assert_eq!(nearest_indexed(0x80, 0x80, 0x80), 244);
        assert_eq!(nearest_indexed(8, 8, 8), 232);
        assert_eq!(nearest_indexed(238, 238, 238), 255);
        // A near-grey with a tint still picks the ramp when it is closer.
        assert_eq!(nearest_indexed(0x7c, 0x87, 0x93), 102);
    }

    #[test]
    fn the_theme_colours_keep_their_hue() {
        // The dark theme's lime (#c6f135) and wire (#8ab8ff).
        assert_eq!(nearest_indexed(0xc6, 0xf1, 0x35), 191);
        assert_eq!(nearest_indexed(0x8a, 0xb8, 0xff), 111);
        // Paper's background (#efebe3): a warm near-white.
        assert_eq!(nearest_indexed(0xef, 0xeb, 0xe3), 255);
    }
}
