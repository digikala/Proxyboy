//! The widget gallery: every widget of `src/widgets` on one screen, for the verifier and
//! the parity reviewer to look at beside the app's (`crates/proxyboy-app/src/widgets/
//! gallery.rs`, which this follows in spirit).
//!
//! ```sh
//! cargo run -p proxyboy-tui --example tui_gallery
//! ```
//!
//! An example rather than a flag of `proxyboy`, so it starts without the engine or the
//! data folder: it compiles the crate's terminal, theme and widget modules by path, as
//! the app's gallery does. It starts in the dark theme; the Theme row repaints
//! everything in another.
//!
//! Keys: Tab and Shift+Tab walk the controls, each answers its own keys while it has
//! the focus (Enter, Space, the arrows, `j` and `k`), the mouse clicks, drags the
//! splitters and scrolls the rule list. Esc steps back once (closes the dialog or the
//! open select, leaves the field) and quits when there is nothing to step back from;
//! `q` quits unless the field has the focus.

// The modules are the crate's; the gallery uses only part of them.
#![allow(dead_code)]

#[path = "../src/terminal.rs"]
mod terminal;
#[path = "../src/theme/mod.rs"]
mod theme;
#[path = "../src/widgets/mod.rs"]
mod widgets;

use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyCode};
use proxyboy_core::TraceLevel;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use theme::{Theme, THEMES};
use widgets::button::{button, ButtonRow, ButtonVariant};
use widgets::checkbox::{checkbox, Checkbox};
use widgets::dialog::{dialog, Dialog};
use widgets::field::{field, Field};
use widgets::filter_chip::{filter_chip, FilterChip};
use widgets::kbd::kbd_span;
use widgets::level_badge::level_badge;
use widgets::live_chip::{live_chip, LiveChip, Tone};
use widgets::rule_list::{rule_list, rule_row, RuleList, RuleListEvent};
use widgets::segmented::{segmented, Segmented, SegmentedOption};
use widgets::select::{select, Select, SelectOption};
use widgets::splitter::{splitter, Direction, Fixed, Splitter};
use widgets::status_color::status_span;
use widgets::switch::{switch, Switch};
use widgets::tabs::{tabs, Tabs, TabsVariant};
use widgets::tag::tag;
use widgets::toast::toast;
use widgets::{caption, card, cols, empty_state, key, rows, WidgetEvent};

/// ui.ts `showToast`.
const TOAST: Duration = Duration::from_millis(2600);

/// The controls Tab walks, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Theme,
    Buttons,
    Switch(usize),
    Check(usize),
    Layout,
    Flows,
    Select,
    Field,
    Filter(usize),
    Chip,
    Tabs,
    Parts,
    Rules,
    Sources,
    Inspector,
    Actions,
}

const SLOTS: [Slot; 21] = [
    Slot::Theme,
    Slot::Buttons,
    Slot::Switch(0),
    Slot::Switch(1),
    Slot::Switch(2),
    Slot::Check(0),
    Slot::Check(1),
    Slot::Check(2),
    Slot::Layout,
    Slot::Flows,
    Slot::Select,
    Slot::Field,
    Slot::Filter(0),
    Slot::Filter(1),
    Slot::Chip,
    Slot::Tabs,
    Slot::Parts,
    Slot::Rules,
    Slot::Sources,
    Slot::Inspector,
    Slot::Actions,
];

struct Gallery {
    theme: Theme,
    focus: Option<usize>,
    themes: Segmented,
    buttons: ButtonRow,
    switches: Vec<Switch>,
    disabled_switches: [Switch; 2],
    checks: Vec<Checkbox>,
    disabled_checks: [Checkbox; 2],
    layout: Segmented,
    flows: Segmented,
    select: Select,
    small_select: Select,
    disabled_select: Select,
    host: Field,
    disabled_field: Field,
    filters: Vec<FilterChip>,
    chips: Vec<LiveChip>,
    link: LiveChip,
    inspector_tabs: Tabs,
    parts: Tabs,
    rules: RuleList,
    sources: Splitter,
    inspector: Splitter,
    actions: ButtonRow,
    dialog: Option<Dialog>,
    toast: Option<(String, Instant)>,
    quit: bool,
}

/// The `<option>`s of FindRow.tsx's "Where to look" select.
fn fields() -> Vec<SelectOption> {
    vec![
        SelectOption::new("url", "URL"),
        SelectOption::new("host", "Host"),
        SelectOption::new("path", "Path"),
        SelectOption::new("headers", "Headers"),
        SelectOption::new("body", "Body"),
    ]
}

impl Gallery {
    fn new() -> Self {
        let mut g = Gallery {
            theme: Theme::dark().for_terminal(),
            focus: Some(0),
            themes: segmented(
                THEMES
                    .iter()
                    .map(|t| SegmentedOption::new(t.label))
                    .collect(),
                0,
                "Theme",
            )
            .small(true),
            buttons: ButtonRow::new(vec![
                button("Raised"),
                button("Ghost").variant(ButtonVariant::Ghost),
                button("Signal").variant(ButtonVariant::Signal),
                button("Danger").variant(ButtonVariant::Danger),
                button("Disabled").disabled(true),
                button("New").hint("⌘N"),
            ]),
            switches: (0..3)
                .map(|i| switch(i != 1, format!("Switch {i}")).with_label(true))
                .collect(),
            disabled_switches: [
                switch(true, "Disabled on").with_label(true).disabled(true),
                switch(false, "Disabled off")
                    .with_label(true)
                    .disabled(true),
            ],
            checks: vec![
                checkbox(true, "Follow new flows"),
                checkbox(false, "Show requests"),
                checkbox(
                    false,
                    "Only paired devices may use it (everyone else gets a 403)",
                ),
            ],
            disabled_checks: [
                checkbox(true, "Disabled").disabled(true),
                checkbox(false, "Disabled off").disabled(true),
            ],
            layout: segmented(
                vec![
                    SegmentedOption::new("Right"),
                    SegmentedOption::new("Bottom"),
                    SegmentedOption::new("Hidden").disabled(true),
                ],
                0,
                "Where the inspector goes",
            ),
            flows: segmented(
                vec![
                    SegmentedOption::new("All"),
                    SegmentedOption::new("HTTP"),
                    SegmentedOption::new("WebSocket"),
                ],
                0,
                "Which flows",
            )
            .small(true),
            select: select(fields(), "url").label("Where to look"),
            small_select: select(fields(), "host").small(true),
            disabled_select: select(fields(), "path").disabled(true),
            host: field("Host")
                .placeholder("api.example.com")
                .hint("A host, host:port or a URL"),
            disabled_field: field("").value("not editable").disabled(true),
            filters: vec![
                filter_chip(true, "2xx").title("Responses with this status"),
                filter_chip(false, "4xx").title("Responses with this status"),
            ],
            chips: vec![
                live_chip().verb("mock").text("api.example.com/v1/home"),
                live_chip().verb("expose").text(":3000").tone(Tone::Warn),
                live_chip().verb("expose").text(":80").tone(Tone::Err),
                live_chip().text("on").small(true),
                live_chip()
                    .verb("expose")
                    .text("open · the port answered with a warning that is long")
                    .tone(Tone::Warn),
            ],
            link: live_chip()
                .verb("redirect")
                .text("click me")
                .title("Open Redirects")
                .clickable(true),
            inspector_tabs: tabs(
                ["Summary", "Request", "Response", "Cookies", "Auth"]
                    .map(String::from)
                    .to_vec(),
                Some(0),
            )
            .variant(TabsVariant::Underline),
            parts: tabs(
                ["headers", "body", "raw"].map(String::from).to_vec(),
                Some(0),
            ),
            rules: rule_list(
                "Mocks",
                "Answer requests with a file instead of the server.",
                true,
            )
            .rows(vec![
                rule_row(
                    "Mock GET api.example.com/v1/home",
                    true,
                    "GET api.example.com/v1/home",
                    "home.json",
                )
                .count("12"),
                rule_row(
                    "Mock POST api.example.com/v1/login",
                    true,
                    "POST api.example.com/v1/login",
                    "login.json",
                )
                .count("not open")
                .count_title("Port 3000 is already in use"),
                rule_row(
                    "Mock * cdn.example.com/*.png",
                    false,
                    "* cdn.example.com/*.png",
                    "images/",
                )
                .count("never"),
            ])
            .selected(Some(0)),
            sources: splitter(Direction::Row, Fixed::First, 16, "gallery-sources")
                .min(8)
                .max(30)
                .min_other(16),
            inspector: splitter(Direction::Column, Fixed::Second, 3, "gallery-inspector")
                .min(2)
                .max(8)
                .min_other(2),
            actions: ButtonRow::new(vec![
                button("Open dialog"),
                button("Show toast").variant(ButtonVariant::Ghost),
            ]),
            dialog: None,
            toast: None,
            quit: false,
        };
        let err = g.theme.err_text();
        g.rules.rows[1].count_style = Some(err);
        g.set_focus(Some(0));
        g
    }

    fn slot(&self) -> Option<Slot> {
        self.focus.map(|i| SLOTS[i])
    }

    fn set_focus(&mut self, focus: Option<usize>) {
        self.focus = focus;
        let at = self.slot();
        self.themes.focused = at == Some(Slot::Theme);
        let buttons = (at == Some(Slot::Buttons)).then_some(self.buttons.focused.unwrap_or(0));
        self.buttons.set_focus(buttons);
        for (i, s) in self.switches.iter_mut().enumerate() {
            s.focused = at == Some(Slot::Switch(i));
        }
        for (i, c) in self.checks.iter_mut().enumerate() {
            c.focused = at == Some(Slot::Check(i));
        }
        self.layout.focused = at == Some(Slot::Layout);
        self.flows.focused = at == Some(Slot::Flows);
        self.select.focused = at == Some(Slot::Select);
        self.host.focused = at == Some(Slot::Field);
        for (i, c) in self.filters.iter_mut().enumerate() {
            c.focused = at == Some(Slot::Filter(i));
        }
        self.link.focused = at == Some(Slot::Chip);
        self.inspector_tabs.focused = at == Some(Slot::Tabs);
        self.parts.focused = at == Some(Slot::Parts);
        self.rules.focused = at == Some(Slot::Rules);
        self.sources.focused = at == Some(Slot::Sources);
        self.inspector.focused = at == Some(Slot::Inspector);
        let actions = (at == Some(Slot::Actions)).then_some(self.actions.focused.unwrap_or(0));
        self.actions.set_focus(actions);
    }

    fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    fn open_dialog(&mut self) {
        self.dialog = Some(
            dialog("Software update").width(64).body_height(12).footer(
                ButtonRow::new(vec![button("Close")])
                    .right_aligned(true)
                    .focus(Some(0)),
            ),
        );
    }

    fn update(&mut self, event: Event) {
        if let Some(d) = &mut self.dialog {
            match d.handle(&event) {
                Some(WidgetEvent::Cancelled) | Some(WidgetEvent::Selected(_)) => {
                    self.dialog = None;
                    self.say("Dialog closed");
                }
                _ => {}
            }
            return;
        }
        if self.select.open {
            if let Some(WidgetEvent::Selected(_)) = self.select.handle(&event) {
                let chosen = self.select.value().unwrap_or_default().to_string();
                self.say(format!("chosen: {chosen}"));
            }
            return;
        }
        if let Some(k) = key(&event) {
            match k.code {
                KeyCode::Tab => return self.step(true),
                KeyCode::BackTab => return self.step(false),
                KeyCode::Esc if self.slot() == Some(Slot::Field) => {
                    return self.set_focus(None);
                }
                KeyCode::Esc => {
                    self.quit = true;
                    return;
                }
                KeyCode::Char('q') if self.slot() != Some(Slot::Field) => {
                    self.quit = true;
                    return;
                }
                _ => {}
            }
            return self.focused_key(&event);
        }
        if let Event::Paste(_) = event {
            self.host.handle(&event);
            return;
        }
        self.pointer(&event);
    }

    fn step(&mut self, forward: bool) {
        let n = SLOTS.len();
        let next = match (self.focus, forward) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        };
        self.set_focus(Some(next));
    }

    /// A key goes to the control that has the focus, and only to it.
    fn focused_key(&mut self, event: &Event) {
        let Some(slot) = self.slot() else {
            return;
        };
        match slot {
            Slot::Theme => self.theme_event(event),
            Slot::Buttons => self.buttons_event(event),
            Slot::Switch(i) => {
                self.switches[i].handle(event);
            }
            Slot::Check(i) => {
                self.checks[i].handle(event);
            }
            Slot::Layout => {
                self.layout.handle(event);
            }
            Slot::Flows => {
                self.flows.handle(event);
            }
            Slot::Select => {
                self.select.handle(event);
            }
            Slot::Field => {
                self.host.handle(event);
            }
            Slot::Filter(i) => {
                self.filters[i].handle(event);
            }
            Slot::Chip => self.chip_event(event),
            Slot::Tabs => {
                self.inspector_tabs.handle(event);
            }
            Slot::Parts => {
                self.parts.handle(event);
            }
            Slot::Rules => self.rules_event(event),
            Slot::Sources => {
                self.sources.handle(event);
            }
            Slot::Inspector => {
                self.inspector.handle(event);
            }
            Slot::Actions => self.actions_event(event),
        }
    }

    fn theme_event(&mut self, event: &Event) {
        if let Some(WidgetEvent::Selected(i)) = self.themes.handle(event) {
            self.theme = Theme::of(THEMES[i].id).for_terminal();
            let err = self.theme.err_text();
            self.rules.rows[1].count_style = Some(err);
        }
    }

    fn buttons_event(&mut self, event: &Event) {
        if let Some(WidgetEvent::Selected(i)) = self.buttons.handle(event) {
            let label = self.buttons.buttons[i].label.clone();
            self.say(format!("Clicked {label}"));
        }
    }

    fn chip_event(&mut self, event: &Event) {
        if self.link.handle(event) == Some(WidgetEvent::Pressed) {
            self.say("Opened Redirects");
        }
    }

    fn rules_event(&mut self, event: &Event) {
        if let Some(RuleListEvent::New) = self.rules.handle(event) {
            self.say("New mock");
        }
    }

    fn actions_event(&mut self, event: &Event) {
        match self.actions.handle(event) {
            Some(WidgetEvent::Selected(0)) => self.open_dialog(),
            Some(WidgetEvent::Selected(_)) => {
                self.say("Could not reach the proxy engine: connection refused")
            }
            _ => {}
        }
    }

    /// The mouse goes to every control; each knows where it was drawn.
    fn pointer(&mut self, event: &Event) {
        // A drag in progress belongs to its splitter.
        if self.inspector.dragging {
            self.inspector.handle(event);
            return;
        }
        if self.sources.dragging {
            self.sources.handle(event);
            return;
        }
        if self.inspector.handle(event).is_some() || self.sources.handle(event).is_some() {
            return;
        }
        self.theme_event(event);
        self.buttons_event(event);
        for s in &mut self.switches {
            s.handle(event);
        }
        for c in &mut self.checks {
            c.handle(event);
        }
        self.layout.handle(event);
        self.flows.handle(event);
        if self.select.handle(event) == Some(WidgetEvent::Pressed) {
            self.set_focus(SLOTS.iter().position(|s| *s == Slot::Select));
        }
        self.small_select.handle(event);
        if self.host.handle(event) == Some(WidgetEvent::Pressed) {
            self.set_focus(SLOTS.iter().position(|s| *s == Slot::Field));
        }
        for c in &mut self.filters {
            c.handle(event);
        }
        self.chip_event(event);
        self.inspector_tabs.handle(event);
        self.parts.handle(event);
        self.rules_event(event);
        self.actions_event(event);
    }

    fn tick(&mut self) -> bool {
        if let Some((_, at)) = &self.toast {
            if at.elapsed() >= TOAST {
                self.toast = None;
                return true;
            }
        }
        false
    }

    fn draw(&self, f: &mut Frame) {
        let t = &self.theme;
        let area = f.area();
        f.buffer_mut().set_style(area, t.page());
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(" Proxyboy widgets", t.text().add_modifier(Modifier::BOLD)),
                Span::styled(
                    "   Tab next  Shift+Tab back  Esc back  q quit",
                    t.dim_text(),
                ),
            ])),
            rows(area, 0, 1),
        );
        let body = rows(area, 2, area.height.saturating_sub(3));
        let left_w = 74.min(body.width);
        let left = cols(body, 1, left_w.saturating_sub(1));
        let right = cols(body, left_w + 2, body.width.saturating_sub(left_w + 3));
        self.draw_left(f, left);
        self.draw_right(f, right);

        // The status bar: what the focused control is, as the hint bar will say.
        let hint = match self.slot() {
            Some(Slot::Theme) => "Theme".to_string(),
            Some(Slot::Switch(i)) => self.switches[i].label.clone(),
            Some(Slot::Layout) => self.layout.label.clone(),
            Some(Slot::Flows) => self.flows.label.clone(),
            Some(Slot::Select) => self.select.label.clone().unwrap_or_default(),
            Some(Slot::Filter(i)) => self.filters[i].title.clone().unwrap_or_default(),
            Some(Slot::Chip) => self.link.title.clone().unwrap_or_default(),
            Some(Slot::Rules) => self.rules.toggle.label.clone(),
            Some(Slot::Sources) => "Resize the side-by-side panes".to_string(),
            Some(Slot::Inspector) => "Resize the stacked panes".to_string(),
            _ => String::new(),
        };
        let status = rows(area, area.height.saturating_sub(1), 1);
        f.render_widget(
            Paragraph::new(widgets::tooltip::hint(&format!(" {hint}"), status.width, t)),
            status,
        );

        // Popups last (D5): the open select, the dialog, then the toast over all.
        self.select.draw_popup(f, area, t);
        if let Some(d) = &self.dialog {
            let inner = d.draw(f, area, t);
            let mut lines = vec![
                Line::styled(" Proxyboy 1.1.1 is the latest version.", t.text()),
                Line::raw(""),
            ];
            lines.extend((1..=30).map(|i| Line::raw(format!(" Line {i} of a long change log"))));
            f.render_widget(Paragraph::new(lines), inner);
        }
        if let Some((text, _)) = &self.toast {
            toast(text.clone()).draw(f, area, t);
        }
    }

    fn draw_left(&self, f: &mut Frame, area: Rect) {
        let t = &self.theme;
        // A row of air between sections where the terminal is tall enough.
        let gap = u16::from(area.height >= 41);
        let mut y = 0;
        let mut section = |f: &mut Frame, title: &str, height: u16| -> Rect {
            caption::draw(f, rows(area, y, 1), title, t);
            let r = rows(area, y + 1, height);
            y += 1 + height + gap;
            r
        };

        let r = section(f, "Theme", 1);
        self.themes.draw(f, r, t);

        let r = section(f, "Button", 1);
        self.buttons.draw(f, r, t);

        let r = section(f, "Switch", 1);
        let mut x = 0;
        for s in self.switches.iter().chain(&self.disabled_switches) {
            s.draw(f, cols(r, x, s.width()), t);
            x += s.width() + 2;
        }

        let r = section(f, "Checkbox", 3);
        let mut x = 0;
        for c in &self.checks[..2] {
            c.draw(f, cols(rows(r, 0, 1), x, c.width()), t);
            x += c.width() + 2;
        }
        self.checks[2].draw(f, rows(r, 1, 1), t);
        let mut x = 0;
        for c in &self.disabled_checks {
            c.draw(f, cols(rows(r, 2, 1), x, c.width()), t);
            x += c.width() + 2;
        }

        let r = section(f, "Segmented", 1);
        self.layout.draw(f, cols(r, 0, self.layout.width()), t);
        self.flows
            .draw(f, cols(r, self.layout.width() + 2, self.flows.width()), t);

        let r = section(f, "TextInput, Select, Field", 4);
        let w = self.select.width();
        self.select.draw(f, cols(rows(r, 0, 1), 0, w), t);
        self.small_select.draw(f, cols(rows(r, 0, 1), w + 1, w), t);
        self.disabled_select
            .draw(f, cols(rows(r, 0, 1), 2 * w + 2, w), t);
        f.render_widget(
            Paragraph::new(Span::styled(
                format!("chosen: {}", self.select.value().unwrap_or_default()),
                t.muted_text(),
            )),
            cols(rows(r, 0, 1), 3 * w + 4, 20),
        );
        self.host.draw(f, cols(rows(r, 1, 3), 0, 30), t);
        self.disabled_field.draw(f, cols(rows(r, 2, 1), 32, 20), t);

        let r = section(f, "Tag, Kbd, LiveChip, FilterChip", 4);
        f.render_widget(
            Paragraph::new(Line::from(vec![
                tag("mock", t),
                Span::raw(" "),
                tag("redirect", t),
                Span::raw(" "),
                tag("script", t),
                Span::raw("  "),
                kbd_span("⌘K", false, t),
                Span::raw(" "),
                kbd_span("⌥⌘S", false, t),
                Span::raw(" "),
                kbd_span("⌘⌫", true, t),
            ])),
            rows(r, 0, 1),
        );
        let mut x = 0;
        for chip in &self.chips[..4] {
            chip.draw(f, cols(rows(r, 1, 1), x, chip.width()), t);
            x += chip.width() + 1;
        }
        self.chips[4].draw(f, cols(rows(r, 2, 1), 0, 36), t);
        self.link
            .draw(f, cols(rows(r, 2, 1), 38, self.link.width()), t);
        let mut x = 0;
        for chip in &self.filters {
            chip.draw(f, cols(rows(r, 3, 1), x, chip.width()), t);
            x += chip.width() + 1;
        }

        let r = section(f, "Tabs", 3);
        self.inspector_tabs.draw(f, rows(r, 0, 2), t);
        self.parts.draw(f, rows(r, 2, 1), t);

        let r = section(f, "Caption, Card, LevelBadge, statusColor, EmptyState", 5);
        let inner = card::card().title("Live rules").draw(f, cols(r, 0, 30), t);
        caption::draw(f, rows(inner, 0, 1), "Live rules", t);
        caption::draw(f, rows(inner, 1, 1), "Paired devices and their hosts", t);
        let mut spans = Vec::new();
        for level in [
            TraceLevel::Debug,
            TraceLevel::Info,
            TraceLevel::Warn,
            TraceLevel::Error,
        ] {
            spans.push(level_badge(level, t));
            spans.push(Span::raw(" "));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), rows(inner, 2, 1));
        let mut spans = Vec::new();
        for status in [Some(101), Some(200), Some(304), Some(404), Some(500), None] {
            spans.push(status_span(status, t));
            spans.push(Span::raw(" "));
        }
        f.render_widget(
            Paragraph::new(Line::from(spans)),
            cols(rows(r, 0, 1), 32, 30),
        );
        empty_state::draw(
            f,
            cols(rows(r, 1, 4), 32, 30),
            "No flows yet. Point an app at the proxy.",
            t,
        );
    }

    fn draw_right(&self, f: &mut Frame, area: Rect) {
        let t = &self.theme;
        caption::draw(f, rows(area, 0, 1), "RuleList, RuleRow", t);
        self.rules.draw(f, rows(area, 1, 13), t);

        caption::draw(f, rows(area, 15, 1), "Splitter, Dialog, Toast", t);
        let frame = rows(area, 16, 9);
        let inner = card::card().draw(f, frame, t);
        let (left, rest) = self.sources.draw(f, inner, t);
        f.render_widget(
            Paragraph::new(Span::styled("sources", t.muted_text())),
            left,
        );
        let (top, bottom) = self.inspector.draw(f, rest, t);
        f.render_widget(Paragraph::new(Span::styled("flows", t.muted_text())), top);
        f.render_widget(
            Paragraph::new(Span::styled("inspector", t.muted_text())),
            bottom,
        );
        self.actions.draw(f, rows(area, 26, 1), t);
    }
}

fn main() -> std::io::Result<()> {
    let mut terminal = terminal::enter()?;
    let mut gallery = Gallery::new();
    let mut dirty = true;
    while !gallery.quit {
        if dirty {
            terminal.draw(|f| gallery.draw(f))?;
            dirty = false;
        }
        if event::poll(Duration::from_millis(100))? {
            gallery.update(event::read()?);
            dirty = true;
        }
        dirty |= gallery.tick();
    }
    Ok(())
}
