//! `statusColor` of `src/components/ui.tsx`: 2xx in the signal colour, 3xx in wire, 4xx
//! and 5xx called out; nothing final yet (1xx, none) steps back.

use gpui::{FontWeight, Hsla};

use crate::theme::Tokens;

/// The two things the class names set: the colour and, for errors, the weight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StatusLook {
    pub color: Hsla,
    pub weight: FontWeight,
}

/// Which token a status is painted in, apart from the theme (tested below).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusTone {
    Faint,
    Err,
    Warn,
    Wire,
    Signal,
}

fn tone(status: Option<u16>) -> StatusTone {
    match status {
        None => StatusTone::Faint,
        Some(s) if s >= 500 => StatusTone::Err,
        Some(s) if s >= 400 => StatusTone::Warn,
        Some(s) if s >= 300 => StatusTone::Wire,
        Some(s) if s >= 200 => StatusTone::Signal,
        Some(_) => StatusTone::Faint,
    }
}

pub fn status_color(status: Option<u16>, t: &Tokens) -> StatusLook {
    let (color, weight) = match tone(status) {
        StatusTone::Faint => (t.faint, FontWeight::NORMAL),
        StatusTone::Err => (t.err, FontWeight::SEMIBOLD),
        StatusTone::Warn => (t.warn, FontWeight::SEMIBOLD),
        StatusTone::Wire => (t.wire, FontWeight::NORMAL),
        StatusTone::Signal => (t.signal_fg, FontWeight::NORMAL),
    };
    StatusLook { color, weight }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_by_class() {
        assert_eq!(tone(None), StatusTone::Faint);
        assert_eq!(tone(Some(101)), StatusTone::Faint);
        assert_eq!(tone(Some(200)), StatusTone::Signal);
        assert_eq!(tone(Some(204)), StatusTone::Signal);
        assert_eq!(tone(Some(301)), StatusTone::Wire);
        assert_eq!(tone(Some(404)), StatusTone::Warn);
        assert_eq!(tone(Some(499)), StatusTone::Warn);
        assert_eq!(tone(Some(500)), StatusTone::Err);
        assert_eq!(tone(Some(503)), StatusTone::Err);
    }
}
