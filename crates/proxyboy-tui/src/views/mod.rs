//! The window's frame and the capture view, from `crates/proxyboy-app/src/views/`. Each
//! view is a `draw(f, area, &mut Model, &Theme)` beside a `handle` that takes the events
//! the frame passes on (CONVENTIONS.md, Framework). The sources, inspector, find row,
//! live rules and command bar have their areas and focus slots in `frame.rs` and are
//! drawn as placeholders until their packages (WP7–WP10) land.

pub mod code_view;
pub mod command_bar;
pub mod context_menu;
pub mod find_row;
pub mod flow_table;
pub mod frame;
pub mod inspector;
pub mod live_rules;
pub mod sources;
pub mod status_bar;
pub mod tab_order;
pub mod top_bar;

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::theme::Theme;
use crate::widgets::width;

/// A run of text on a one-row bar, laid out before it is drawn so that the layout (and
/// with it the bar's tab stops) is known without drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece<S> {
    pub spans: Vec<Span<'static>>,
    /// The column it starts at, from the bar's left edge.
    pub x: u16,
    pub width: u16,
    /// The tab stop it is, if any.
    pub stop: Option<S>,
    /// Sits right after the piece before it, with no gap (the `:` of `ip:port`).
    pub glue: bool,
}

impl<S: Copy> Piece<S> {
    pub fn new(spans: Vec<Span<'static>>, stop: Option<S>) -> Self {
        let width = spans.iter().map(|s| width(&s.content)).sum::<usize>() as u16;
        Self {
            spans,
            x: 0,
            width,
            stop,
            glue: false,
        }
    }

    pub fn glued(mut self) -> Self {
        self.glue = true;
        self
    }

    pub fn text(text: impl Into<String>, style: Style, stop: Option<S>) -> Self {
        Self::new(vec![Span::styled(text.into(), style)], stop)
    }

    pub fn rect(&self, bar: Rect) -> Rect {
        crate::widgets::cols(bar, self.x, self.width)
    }

    pub fn draw(&self, f: &mut Frame, bar: Rect) {
        let area = self.rect(bar);
        if area.width > 0 {
            f.render_widget(Paragraph::new(Line::from(self.spans.clone())), area);
        }
    }
}

/// The columns a row of pieces takes with `gap` columns between them.
pub fn row_width<S>(pieces: &[Piece<S>], gap: u16) -> u16 {
    pieces
        .iter()
        .enumerate()
        .map(|(i, p)| p.width + if i > 0 && !p.glue { gap } else { 0 })
        .sum()
}

/// Places pieces one after another from column `x`, `gap` apart; returns the column
/// after the last.
pub fn place<S>(pieces: &mut [Piece<S>], mut x: u16, gap: u16) -> u16 {
    for (i, piece) in pieces.iter_mut().enumerate() {
        if i > 0 && !piece.glue {
            x += gap;
        }
        piece.x = x;
        x += piece.width;
    }
    x
}

/// A control that has the keyboard: the wire colour of the app's focus ring, underlined
/// so that it shows on any background.
pub fn focused(style: Style, theme: &Theme) -> Style {
    style.fg(theme.wire).add_modifier(Modifier::UNDERLINED)
}

/// A bracketed control of a bar (`[pair]`): the brackets stand for the border and turn
/// wire with the focus, as a `Button`'s do.
pub fn bracketed(label: &str, style: Style, has_focus: bool, theme: &Theme) -> Vec<Span<'static>> {
    let edge = if has_focus {
        Style::new().fg(theme.wire)
    } else {
        Style::new().fg(theme.strong)
    };
    let label_style = if has_focus {
        focused(style, theme)
    } else {
        style
    };
    vec![
        Span::styled("[", edge),
        Span::styled(label.to_string(), label_style),
        Span::styled("]", edge),
    ]
}

#[cfg(test)]
pub(crate) mod test {
    //! A model with the mock's flows and a status, as `--mock --seed 1 --quiet` starts.

    use proxyboy_core::engine::EngineStatus;
    use proxyboy_core::{Network, NetworkKind};
    use proxyboy_host::ProxyStatus;
    use proxyboy_logic::mock_traffic::{default_rules, Mock, MockOptions};

    use crate::model::Model;

    pub fn status(networks: usize) -> ProxyStatus {
        let all = [
            ("192.168.1.20", "en0", NetworkKind::Wifi),
            ("10.8.0.2", "utun4", NetworkKind::Vpn),
        ];
        let networks: Vec<Network> = all[..networks]
            .iter()
            .map(|(ip, interface, kind)| Network {
                ip: ip.to_string(),
                interface: interface.to_string(),
                label: String::new(),
                kind: *kind,
            })
            .collect();
        ProxyStatus {
            engine: EngineStatus {
                running: true,
                capturing: true,
                port: 9090,
                addresses: networks.iter().map(|n| n.ip.clone()).collect(),
                networks,
                error: None,
                exposed_listeners: vec![],
            },
            system_proxy_enabled: false,
        }
    }

    /// The model of `proxyboy --mock --seed 1 --quiet`, loaded, on a Mac with Wi-Fi and a
    /// VPN, at `width` x `height`.
    pub fn model(width: u16, height: u16) -> Model {
        let mut model = Model::default();
        let mock = Mock::new(
            MockOptions {
                seed: 1,
                quiet: true,
                ..MockOptions::default()
            },
            1_700_000_000_000,
        );
        let events = mock
            .events()
            .try_recv()
            .expect("the mock replays its flows");
        let _ = model.flows.apply(events);
        model.app.status = Some(status(2));
        model.app.rules = Some(default_rules());
        model.app.is_mock = true;
        model.size = (width, height);
        model
    }
}
