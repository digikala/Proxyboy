//! The pairing code, as `QRCodeSVG` of qrcode.react draws it in PairPanel.tsx
//! (`size={160} level="M" marginSize={2}`, black on white): the `qrcode` crate's modules
//! painted as rects.

use std::rc::Rc;

use gpui::{canvas, point, prelude::*, px, size, AnyElement, Bounds, Pixels, Role};
use qrcode::{Color, EcLevel, QrCode};

use crate::widgets::tooltip::tooltip;

/// `marginSize={2}`: the quiet zone, in modules, inside the drawn size.
const MARGIN: usize = 2;

/// A code's dark modules, as runs along each row: `(row, first column, length)`.
#[derive(Debug, PartialEq)]
pub struct Qr {
    /// Modules across, quiet zone included.
    cells: usize,
    runs: Vec<(usize, usize, usize)>,
}

impl Qr {
    /// The code of `text` at error correction M; None when it does not fit in a code.
    pub fn new(text: &str) -> Option<Self> {
        let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M).ok()?;
        let width = code.width();
        let colors = code.to_colors();
        let mut runs = Vec::new();
        for y in 0..width {
            let mut x = 0;
            while x < width {
                if colors[y * width + x] == Color::Dark {
                    let start = x;
                    while x < width && colors[y * width + x] == Color::Dark {
                        x += 1;
                    }
                    runs.push((y + MARGIN, start + MARGIN, x - start));
                } else {
                    x += 1;
                }
            }
        }
        Some(Self {
            cells: width + 2 * MARGIN,
            runs,
        })
    }

    /// Whether the module at `(column, row)` is dark, quiet zone included.
    #[cfg(test)]
    pub fn dark(&self, x: usize, y: usize) -> bool {
        self.runs
            .iter()
            .any(|&(row, start, len)| row == y && (start..start + len).contains(&x))
    }
}

/// The code at `side` pixels square, quiet zone included. Module edges fall on device
/// pixels, so neighbouring rects meet without a seam.
pub fn qr_code(qr: Rc<Qr>, side: f32) -> AnyElement {
    let label = "Pairing code";
    gpui::div()
        .id("pair-qr")
        .debug_selector(|| "pair-qr".into())
        .role(Role::Image)
        .aria_label(label)
        .tooltip(tooltip(label))
        .size(px(side))
        .bg(gpui::white())
        .child(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<Pixels>, _, window, _| {
                    let scale = window.scale_factor();
                    let unit = f32::from(bounds.size.width) / qr.cells as f32;
                    // A module edge, snapped to the device pixel grid.
                    let edge = |i: usize| (i as f32 * unit * scale).round() / scale;
                    for &(row, start, len) in &qr.runs {
                        let (x0, x1) = (edge(start), edge(start + len));
                        let (y0, y1) = (edge(row), edge(row + 1));
                        window.paint_quad(gpui::fill(
                            Bounds::new(
                                point(bounds.origin.x + px(x0), bounds.origin.y + px(y0)),
                                size(px(x1 - x0), px(y1 - y0)),
                            ),
                            gpui::black(),
                        ));
                    }
                },
            )
            .size_full(),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_has_its_finder_patterns_and_quiet_zone() {
        let qr = Qr::new("http://192.168.1.10:8888/proxyboy.gate/pair?token=abc").unwrap();
        let width = qr.cells - 2 * MARGIN;
        // Version 1 is 21 modules, each version 4 more.
        assert_eq!((width - 21) % 4, 0);
        // The quiet zone is light all round.
        for i in 0..qr.cells {
            assert!(!qr.dark(i, 0) && !qr.dark(i, 1) && !qr.dark(0, i));
        }
        // The top-left finder: a dark 7×7 ring, light inside it, a dark 3×3 core.
        let m = MARGIN;
        for i in 0..7 {
            assert!(qr.dark(m + i, m) && qr.dark(m, m + i) && qr.dark(m + 6, m + i));
        }
        assert!(!qr.dark(m + 1, m + 1));
        assert!(qr.dark(m + 3, m + 3));
    }
}
