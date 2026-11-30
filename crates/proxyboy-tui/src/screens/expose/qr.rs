//! The pairing code, from `crates/proxyboy-app/src/screens/expose/qr.rs` (`QRCodeSVG` of
//! qrcode.react in PairPanel.tsx: `level="M" marginSize={2}`, black on white): the
//! `qrcode` crate's modules drawn in half blocks, two rows of modules to a row of the
//! terminal. `▀ ▄ █` are allowed here and nowhere else (D7).
//!
//! The ink of a cell is a dark module, its background a light one: black on white in
//! every theme, the one literal white of the app, since scanners want a light quiet zone
//! around dark modules.

use qrcode::{Color, EcLevel, QrCode};

/// `marginSize={2}`: the quiet zone, in modules, all round.
pub const MARGIN: usize = 2;

/// A code's modules, quiet zone included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Qr {
    /// Modules across (and down), quiet zone included.
    pub cells: usize,
    dark: Vec<bool>,
}

impl Qr {
    /// The code of `text` at error correction M; None when it does not fit in a code.
    pub fn new(text: &str) -> Option<Self> {
        let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).ok()?;
        let width = code.width();
        let colors = code.to_colors();
        let cells = width + 2 * MARGIN;
        let mut dark = vec![false; cells * cells];
        for y in 0..width {
            for x in 0..width {
                if colors[y * width + x] == Color::Dark {
                    dark[(y + MARGIN) * cells + x + MARGIN] = true;
                }
            }
        }
        Some(Qr { cells, dark })
    }

    /// Whether the module at `(column, row)` is dark, quiet zone included.
    pub fn dark(&self, x: usize, y: usize) -> bool {
        x < self.cells && y < self.cells && self.dark[y * self.cells + x]
    }

    /// The rows of the terminal the code takes.
    pub fn rows(&self) -> usize {
        self.cells.div_ceil(2)
    }

    /// The code as text: `▀` a dark module over a light one, `▄` the other way round,
    /// `█` both dark, a space both light.
    pub fn text_rows(&self) -> Vec<String> {
        (0..self.rows())
            .map(|row| {
                (0..self.cells)
                    .map(
                        |x| match (self.dark(x, 2 * row), self.dark(x, 2 * row + 1)) {
                            (true, true) => '█',
                            (true, false) => '▀',
                            (false, true) => '▄',
                            (false, false) => ' ',
                        },
                    )
                    .collect()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qrcode::render::unicode::Dense1x2;

    const LINK: &str = "http://192.168.1.10:8888/proxyboy.gate/pair?token=abc";

    #[test]
    fn the_code_has_its_finder_patterns_and_quiet_zone() {
        let qr = Qr::new(LINK).unwrap();
        let width = qr.cells - 2 * MARGIN;
        // Version 1 is 21 modules, each version 4 more.
        assert_eq!((width - 21) % 4, 0);
        for i in 0..qr.cells {
            assert!(!qr.dark(i, 0) && !qr.dark(i, 1) && !qr.dark(0, i));
        }
        // The top-left finder: a dark 7x7 ring, light inside it, a dark 3x3 core.
        let m = MARGIN;
        for i in 0..7 {
            assert!(qr.dark(m + i, m) && qr.dark(m, m + i) && qr.dark(m + 6, m + i));
        }
        assert!(!qr.dark(m + 1, m + 1));
        assert!(qr.dark(m + 3, m + 3));
    }

    /// No decoder is in the lockfile: the half blocks are checked against the qrcode
    /// crate's own half-block rendering of the same code.
    #[test]
    fn the_half_blocks_are_the_crates_own_rendering() {
        for link in [
            LINK,
            "http://10.0.0.5:8888/proxyboy.gate/pair?token=Zm9vYmFyYmF6cXV4cXV1eA",
            "http://[fe80::1]:4000/proxyboy.gate/pair?token=x",
        ] {
            let qr = Qr::new(link).unwrap();
            let code = QrCode::with_error_correction_level(link.as_bytes(), EcLevel::M).unwrap();
            let theirs = code
                .render::<Dense1x2>()
                .quiet_zone(false)
                .module_dimensions(1, 1)
                .build();
            // The rows drawn, the quiet zone cut off: two modules is one row above and
            // two columns each side.
            let width = code.width();
            let drawn = qr.text_rows();
            assert_eq!(drawn.len(), qr.rows());
            assert!(drawn[0].chars().all(|c| c == ' '));
            let ours: Vec<String> = drawn[1..=width.div_ceil(2)]
                .iter()
                .map(|row| row.chars().skip(MARGIN).take(width).collect())
                .collect();
            assert_eq!(ours.join("\n"), theirs, "{link}");
        }
    }
}
