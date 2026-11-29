//! The window's one frame, as placeholders: top bar, live rules strip, the view (sources,
//! flows, inspector) and the status bar. Each region gets its name and size, so the layout
//! and the breakpoints can be looked at before anything is drawn in them (WP5 onwards).

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style, Stylize as _};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::Model;

/// Under this many columns the sources column hides and the inspector goes below the
/// flows; under `FULL_TABLE` the optional flow columns hide (PLAN.md section 4, Layout).
const NARROW: u16 = 100;
const FULL_TABLE: u16 = 140;

pub fn draw(f: &mut Frame, model: &Model) {
    let area = f.area();
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // top bar
            Constraint::Length(1), // live rules
            Constraint::Min(3),    // view
            Constraint::Length(1), // status bar
        ])
        .split(area);

    let spinner = ["|", "/", "-", "\\"][(model.ticks / 5 % 4) as usize];
    f.render_widget(
        Paragraph::new(Line::from(vec![
            " ^K ".dim(),
            "> ".cyan(),
            "command".dim(),
            format!(
                "{:>w$}",
                "127.0.0.1:9090  pause  clear  pair ",
                w = (rows[0].width as usize).saturating_sub(14)
            )
            .into(),
        ]))
        .style(Style::default().add_modifier(Modifier::REVERSED)),
        rows[0],
    );
    f.render_widget(
        Paragraph::new(Line::from(vec![" live rules ".dim(), "(none yet)".dim()])),
        rows[1],
    );

    let view = rows[2];
    let wide = view.width >= NARROW;
    if wide {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(22),
                Constraint::Min(40),
                Constraint::Percentage(34),
            ])
            .split(view);
        region(f, cols[0], "sources");
        region(
            f,
            cols[1],
            if view.width >= FULL_TABLE {
                "flows (all columns)"
            } else {
                "flows"
            },
        );
        region(f, cols[2], "inspector");
    } else {
        let halves = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
            .split(view);
        region(f, halves[0], "flows (narrow)");
        region(f, halves[1], "inspector (bottom)");
    }

    let status = Line::from(vec![
        " 0 flows · 0 trace · follow ".into(),
        spinner.dim(),
        "   ".into(),
        "^Q".bold(),
        " quit".dim(),
        "   last key: ".dim(),
        model.last_key.clone().unwrap_or_default().into(),
        format!("   {}x{}", area.width, area.height).dim(),
    ]);
    f.render_widget(Paragraph::new(status), rows[3]);
}

fn region(f: &mut Frame, area: Rect, name: &str) {
    let block = Block::default()
        .borders(Borders::ALL)
        .title(format!(" {name} "));
    let inner = block.inner(area);
    f.render_widget(block, area);
    f.render_widget(
        Paragraph::new(format!("{}x{}", inner.width, inner.height)).dim(),
        inner,
    );
}
