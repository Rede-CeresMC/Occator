//! The panel: a line with how the server is, four tabs and the command line, always ready to type in.
//! What is typed goes to it in every tab; the lists use the arrows and Enter while it is empty.

use super::entry::{self, Entry, Kind};
use super::style::{self, BAD, DIM, INK, JOIN, LINE, OK, PLUGIN, SOFT, WARN, bold, fg};
use super::{EventRow, Snapshot, complete, input::Input};
use crate::lang::{number, tr};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Sparkline};
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

const CTRL_C_AGAIN: Duration = Duration::from_secs(4);
const SIDE: u16 = 30;
/// lower than this, the lines of the server take the place of everything that can be left out
const LOW: u16 = 14;
/// rows of each step of the mouse wheel
const WHEEL: usize = 3;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Console,
    Players,
    Plugins,
    Worlds,
}

const TABS: [Tab; 4] = [Tab::Console, Tab::Players, Tab::Plugins, Tab::Worlds];

impl Tab {
    fn name(self) -> String {
        match self {
            Tab::Console => "Console".into(),
            Tab::Players => tr!("Jogadores", "Players"),
            Tab::Plugins => "Plugins".into(),
            Tab::Worlds => tr!("Mundos", "Worlds"),
        }
    }
}

/// Something to do with what is chosen in a list.
struct Action {
    name: String,
    command: String,
    /// goes to the command line to be finished or confirmed there
    write: bool,
}

struct Menu {
    title: String,
    actions: Vec<Action>,
    at: usize,
}

pub struct Panel {
    pub tab: Tab,
    pub input: Input,
    snapshot: Arc<Snapshot>,
    lines: Vec<Entry>,
    /// how many the server had when these were copied
    total: u64,
    /// rows above the end
    scroll: usize,
    /// rows and columns of the lines on the screen, and where they and the tabs were drawn
    page: usize,
    columns: usize,
    log: Rect,
    tabs: Rect,
    /// the bar at the side is being dragged
    dragging: bool,
    /// the wheel scrolls; off, the mouse selects text as in any terminal
    mouse: bool,
    details: bool,
    chosen: [usize; 4],
    menu: Option<Menu>,
    asked_to_stop: Option<Instant>,
    /// what a command asks to run
    out: Vec<String>,
    quit: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Panel {
            tab: Tab::Console,
            input: Input::default(),
            snapshot: Default::default(),
            lines: Vec::new(),
            total: 0,
            scroll: 0,
            page: 10,
            columns: 80,
            log: Rect::default(),
            tabs: Rect::default(),
            dragging: false,
            mouse: true,
            details: false,
            chosen: [0; 4],
            menu: None,
            asked_to_stop: None,
            out: Vec::new(),
            quit: false,
        }
    }
}

fn enter() -> std::io::Result<()> {
    crossterm::terminal::enable_raw_mode()?;
    crossterm::execute!(std::io::stdout(), crossterm::terminal::EnterAlternateScreen, event::EnableBracketedPaste, event::EnableMouseCapture)
}

fn leave() {
    let _ = crossterm::execute!(std::io::stdout(), event::DisableMouseCapture, event::DisableBracketedPaste, crossterm::terminal::LeaveAlternateScreen, crossterm::cursor::Show);
    let _ = crossterm::terminal::disable_raw_mode();
}

pub fn run(tx: &Sender<String>) -> std::io::Result<()> {
    enter()?;
    let mut panel = Panel::default();
    let done = watch(&mut panel, tx);
    leave();
    // what was on the panel's own screen: the end of it stays readable
    let last = super::shared().lines.iter().filter(|l| l.kind != Kind::Detail).rev().take(15).cloned().collect::<Vec<_>>();
    for l in last.iter().rev() {
        super::simple::write_line(&l.spans())?;
    }
    done
}

fn watch(panel: &mut Panel, tx: &Sender<String>) -> std::io::Result<()> {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::CrosstermBackend::new(std::io::stdout()))?;
    // the text console of Linux has no second screen
    terminal.clear()?;
    let (mut version, mut stale) = (0, true);
    let mut drawn = Instant::now();
    loop {
        let closing = super::closing();
        {
            let s = super::shared();
            if s.total != panel.total {
                panel.news(&s.lines, s.total);
                stale = true;
            }
            if s.version != version {
                version = s.version;
                panel.renew(s.snapshot.clone().unwrap_or_default());
                stale = true;
            }
        }
        // the question of Ctrl+C goes away by itself
        if panel.asked_to_stop.is_some_and(|t| t.elapsed() > CTRL_C_AGAIN) {
            panel.asked_to_stop = None;
            stale = true;
        }
        if stale || closing || drawn.elapsed().as_secs() >= 1 {
            terminal.draw(|f| panel.draw(f))?;
            (stale, drawn) = (false, Instant::now());
        }
        if closing {
            terminal.clear()?;
            return Ok(());
        }
        // everything that was typed at once, before drawing again
        let mut wait = Duration::from_millis(60);
        while event::poll(wait)? {
            wait = Duration::ZERO;
            let event = event::read()?;
            // the mouse just passing over changes nothing
            if matches!(event, Event::Mouse(m) if m.kind == MouseEventKind::Moved) {
                continue;
            }
            stale = true;
            match event {
                Event::Key(k) if k.kind == KeyEventKind::Release => {}
                Event::Key(k) if k.code == KeyCode::F(6) => {
                    panel.mouse = !panel.mouse;
                    if panel.mouse {
                        crossterm::execute!(std::io::stdout(), event::EnableMouseCapture)?;
                    } else {
                        crossterm::execute!(std::io::stdout(), event::DisableMouseCapture)?;
                    }
                }
                Event::Key(k) => panel.key(k),
                Event::Mouse(m) => panel.mouse(m),
                Event::Paste(text) => panel.input.insert(&text.replace(['\n', '\r'], " ")),
                _ => {}
            }
            for line in panel.out.drain(..) {
                let _ = tx.send(line);
            }
            if std::mem::take(&mut panel.quit) {
                crate::server::SHUTDOWN.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
    }
}

impl Panel {
    fn news(&mut self, lines: &std::collections::VecDeque<Entry>, total: u64) {
        let new = ((total - self.total) as usize).min(lines.len());
        let added: Vec<Entry> = lines.iter().skip(lines.len() - new).cloned().collect();
        if self.scroll > 0 {
            // who is reading old lines keeps seeing them
            self.scroll += added.iter().filter(|e| self.shows(e)).map(|e| entry::wrap(e.spans(), self.columns, 10).len()).sum::<usize>();
        }
        self.lines.extend(added);
        let extra = self.lines.len().saturating_sub(super::KEEP);
        self.lines.drain(..extra);
        self.total = total;
    }

    /// The lists change by themselves (somebody joins, another plugin takes more): the line in use
    /// stays on the same name.
    fn renew(&mut self, new: Arc<Snapshot>) {
        let names = |s: &Snapshot, tab: usize| -> Vec<String> {
            match TABS[tab] {
                Tab::Console => Vec::new(),
                Tab::Players => s.players.iter().map(|p| p.name.clone()).collect(),
                Tab::Plugins => s.plugins.iter().map(|p| p.name.clone()).collect(),
                Tab::Worlds => s.worlds.iter().map(|w| w.folder.clone()).collect(),
            }
        };
        for (tab, at) in self.chosen.iter_mut().enumerate() {
            let name = names(&self.snapshot, tab).into_iter().nth(*at);
            if let Some(now) = names(&new, tab).iter().position(|n| Some(n) == name.as_ref()) {
                *at = now;
            }
        }
        self.snapshot = new;
    }

    fn shows(&self, e: &Entry) -> bool {
        self.details || e.kind != Kind::Detail
    }

    fn rows(&self) -> usize {
        match self.tab {
            Tab::Console => 0,
            Tab::Players => self.snapshot.players.len(),
            Tab::Plugins => self.snapshot.plugins.len(),
            Tab::Worlds => self.snapshot.worlds.len(),
        }
    }

    /// The line of the list in use, always one that exists.
    fn at(&self) -> usize {
        self.chosen[self.tab as usize].min(self.rows().saturating_sub(1))
    }

    pub fn key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && matches!(k.code, KeyCode::Char('c' | 'C')) {
            if self.asked_to_stop.is_some() {
                self.quit = true;
            } else {
                self.asked_to_stop = Some(Instant::now());
            }
            return;
        }
        self.asked_to_stop = None;
        if let Some(menu) = &mut self.menu {
            let n = menu.actions.len();
            match k.code {
                KeyCode::Up => menu.at = (menu.at + n - 1) % n,
                KeyCode::Down | KeyCode::Tab => menu.at = (menu.at + 1) % n,
                KeyCode::Esc => self.menu = None,
                KeyCode::Enter => {
                    let at = menu.at;
                    let a = self.menu.take().map(|mut m| m.actions.swap_remove(at));
                    match a {
                        Some(a) if a.write => self.input.set(&a.command),
                        Some(a) => self.out.push(a.command),
                        None => {}
                    }
                }
                _ => {}
            }
            return;
        }
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let empty = self.input.text.is_empty();
        let list = self.tab != Tab::Console && empty;
        let at = self.at();
        match k.code {
            KeyCode::F(n @ 1..=4) => self.tab = TABS[n as usize - 1],
            KeyCode::F(5) => (self.details, self.scroll) = (!self.details, 0),
            KeyCode::Char(c @ '1'..='4') if alt && !ctrl => self.tab = TABS[c as usize - '1' as usize],
            KeyCode::BackTab => self.tab = TABS[(self.tab as usize + 1) % 4],
            KeyCode::Tab if empty => self.tab = TABS[(self.tab as usize + 1) % 4],
            KeyCode::PageUp => self.wheel(true, self.page.saturating_sub(1).max(1)),
            KeyCode::PageDown => self.wheel(false, self.page.saturating_sub(1).max(1)),
            KeyCode::Up if ctrl || k.modifiers.contains(KeyModifiers::SHIFT) => self.wheel(true, 1),
            KeyCode::Down if ctrl || k.modifiers.contains(KeyModifiers::SHIFT) => self.wheel(false, 1),
            KeyCode::Home if empty || ctrl => self.wheel(true, usize::MAX),
            KeyCode::End if empty || ctrl => self.wheel(false, usize::MAX),
            KeyCode::Up if list => self.chosen[self.tab as usize] = at.saturating_sub(1),
            KeyCode::Down if list => self.chosen[self.tab as usize] = (at + 1).min(self.rows().saturating_sub(1)),
            KeyCode::Enter if list => self.menu = self.options(),
            KeyCode::Enter => {
                self.out.extend(self.input.take());
                self.scroll = 0;
            }
            KeyCode::Esc if !empty => self.input.set(""),
            KeyCode::Esc => (self.tab, self.scroll) = (Tab::Console, 0),
            _ => {
                let snapshot = self.snapshot.clone();
                self.input.key(k, &snapshot);
            }
        }
    }

    /// So many rows up or down in the lines, or in the list of the tab.
    fn wheel(&mut self, up: bool, rows: usize) {
        if self.tab == Tab::Console {
            // drawing stops it at the first line
            self.scroll = if up { self.scroll.saturating_add(rows) } else { self.scroll.saturating_sub(rows) };
        } else {
            let last = self.rows().saturating_sub(1);
            let at = self.at();
            self.chosen[self.tab as usize] = if up { at.saturating_sub(rows) } else { at.saturating_add(rows).min(last) };
        }
    }

    pub fn mouse(&mut self, m: MouseEvent) {
        let at = Position::new(m.column, m.row);
        let up = m.kind == MouseEventKind::ScrollUp;
        match m.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => match &mut self.menu {
                Some(menu) => menu.at = if up { menu.at.saturating_sub(1) } else { (menu.at + 1).min(menu.actions.len() - 1) },
                None => self.wheel(up, if self.tab == Tab::Console { WHEEL } else { 1 }),
            },
            MouseEventKind::Down(MouseButton::Left) if self.menu.is_none() => {
                if self.tabs.contains(at) {
                    let mut x = self.tabs.x + 1;
                    for t in TABS {
                        let w = t.name().chars().count() as u16 + 6;
                        if (x..x + w).contains(&m.column) {
                            self.tab = t;
                        }
                        x += w;
                    }
                }
                self.dragging = self.tab == Tab::Console && self.log.contains(at) && m.column + 1 == self.log.right();
                self.drag(m.row);
            }
            MouseEventKind::Drag(MouseButton::Left) => self.drag(m.row),
            MouseEventKind::Up(_) => self.dragging = false,
            _ => {}
        }
    }

    /// The bar goes where the mouse is.
    fn drag(&mut self, row: u16) {
        if !self.dragging || self.log.height < 2 {
            return;
        }
        let last = (self.log.height - 1) as usize;
        let down = (row.saturating_sub(self.log.y) as usize).min(last);
        let all = self.lines.iter().filter(|e| self.shows(e)).map(|e| entry::wrap(e.spans(), self.columns, 10).len()).sum::<usize>();
        self.scroll = all.saturating_sub(self.page) * (last - down) / last;
    }

    /// What can be done with the line in use.
    fn options(&self) -> Option<Menu> {
        let now = |name: String, command: String| Action { name, command, write: false };
        let write = |name: String, command: String| Action { name, command, write: true };
        let at = self.at();
        let (title, actions) = match self.tab {
            Tab::Console => return None,
            Tab::Players => {
                let p = self.snapshot.players.get(at)?;
                let n = quoted(&p.name);
                let mut a = vec![
                    now(tr!("Pôr no criativo", "Put in creative"), format!("gamemode creative {n}")),
                    now(tr!("Pôr no sobrevivência", "Put in survival"), format!("gamemode survival {n}")),
                    if p.op { now(tr!("Tirar operador", "Take operator away"), format!("deop {n}")) } else { write(tr!("Dar operador", "Make operator"), format!("op {n}")) },
                    write(tr!("Expulsar", "Kick"), format!("kick {n} ")),
                    write(tr!("Banir", "Ban"), format!("ban {n} ")),
                ];
                let others = self.snapshot.worlds.iter().filter(|w| w.folder != p.world).take(6);
                a.extend(others.map(|w| now(tr!("Mandar para {}", "Send to {}", w.folder), format!("world {} {n}", w.folder))));
                (p.name.clone(), a)
            }
            Tab::Plugins => {
                let p = self.snapshot.plugins.get(at)?;
                let n = &p.name;
                let a = vec![
                    if p.enabled { now(tr!("Desligar", "Disable"), format!("plugin disable {n}")) } else { now(tr!("Ligar", "Enable"), format!("plugin enable {n}")) },
                    now(tr!("Recarregar todos os plugins", "Reload every plugin"), "reload".into()),
                    now(tr!("Gravar relatório de desempenho", "Write a performance report"), "timings save".into()),
                ];
                (n.clone(), a)
            }
            Tab::Worlds => {
                let w = self.snapshot.worlds.get(at)?;
                let n = &w.folder;
                let mut a = Vec::new();
                if !w.open {
                    a.push(now(tr!("Abrir", "Open"), format!("world load {n}")));
                } else if !w.default {
                    a.push(now(tr!("Fechar", "Close"), format!("world unload {n}")));
                }
                for p in self.snapshot.players.iter().filter(|p| p.world != *n).take(5) {
                    a.push(now(tr!("Mandar {} para cá", "Send {} here", p.name), format!("world {n} {}", quoted(&p.name))));
                }
                a.push(now(tr!("Salvar todos os mundos", "Save every world"), "save-all".into()));
                a.push(write(tr!("Copiar com outro nome", "Copy with another name"), format!("world copy {n} ")));
                a.push(write(tr!("Criar um mundo novo", "Create a new world"), "world create ".into()));
                (n.clone(), a)
            }
        };
        Some(Menu { title, actions, at: 0 })
    }

    pub fn draw(&mut self, f: &mut Frame) {
        let all = f.area();
        if all.width < 30 || all.height < 6 {
            return f.render_widget(Paragraph::new(tr!("Aumente a janela", "Make the window bigger")).style(fg(WARN)), all);
        }
        let low = all.height < LOW;
        let [top, tabs, body, line, command, help] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(if low { 1 } else { 2 }),
            Constraint::Min(1),
            Constraint::Length(if low { 0 } else { 1 }),
            Constraint::Length(1),
            Constraint::Length(if low && self.asked_to_stop.is_none() { 0 } else { 1 }),
        ])
        .areas(all);
        self.tabs = tabs;
        self.draw_top(f, top);
        self.draw_tabs(f, tabs);
        match self.tab {
            Tab::Console => self.draw_console(f, body),
            Tab::Players => self.draw_players(f, body),
            Tab::Plugins => self.draw_plugins(f, body),
            Tab::Worlds => self.draw_worlds(f, body),
        }
        f.render_widget(rule(line.width), line);
        self.draw_command(f, command);
        self.draw_help(f, help);
        if let Some(m) = &self.menu {
            draw_menu(f, body, m);
        }
    }

    fn draw_top(&self, f: &mut Frame, area: Rect) {
        let s = &self.snapshot;
        let mut parts = vec![vec![Span::styled(" OCCATOR ", Style::new().fg(ratatui::style::Color::Indexed(16)).bg(style::OK).add_modifier(Modifier::BOLD)), Span::styled(format!(" {}", s.name), bold(INK))]];
        if s.port == 0 {
            parts.push(vec![Span::styled(tr!("● ligando...", "● starting..."), fg(WARN))]);
        } else {
            let label = |n: String, v: String, c| vec![Span::styled(format!("{n} "), fg(SOFT)), Span::styled(v, bold(c))];
            parts.push(label("TPS".into(), number(s.tps, 1), style::of_tps(s.tps)));
            parts.push(label("Tick".into(), format!("{} ms", number(s.tick, 1)), style::of_tick(s.tick)));
            parts.push(label(tr!("Jogadores", "Players"), format!("{}/{}", s.players.len(), s.max), INK));
            parts.push(label(tr!("Memória", "Memory"), format!("{:.0} MB", s.memory), INK));
            parts.push(label("CPU".into(), format!("{:.0}%", s.cpu), INK));
            parts.push(vec![Span::styled(tr!("● no ar há {}", "● up for {}", time_of(s.up)), fg(OK))]);
        }
        // what does not fit, from the end, is left out
        let mut spans: Vec<Span> = Vec::new();
        for p in parts {
            let w: usize = p.iter().map(Span::width).sum();
            let used: usize = spans.iter().map(Span::width).sum();
            if used + 3 + w > area.width as usize {
                break;
            }
            if !spans.is_empty() {
                spans.push(Span::raw("   "));
            }
            spans.extend(p);
        }
        f.render_widget(Line::from(spans), area);
    }

    fn draw_tabs(&self, f: &mut Frame, area: Rect) {
        let (mut names, mut under) = (vec![Span::raw(" ")], vec![Span::styled("─", fg(LINE))]);
        for (i, t) in TABS.into_iter().enumerate() {
            let on = t == self.tab;
            let name = format!(" {} ", t.name());
            let width = name.chars().count() + 3;
            names.push(Span::styled(format!(" F{}", i + 1), fg(if on { SOFT } else { DIM })));
            names.push(Span::styled(name, if on { bold(INK) } else { fg(SOFT) }));
            names.push(Span::raw(" "));
            under.push(Span::styled(if on { "━" } else { "─" }.repeat(width), fg(if on { OK } else { LINE })));
            under.push(Span::styled("─", fg(LINE)));
        }
        let used: usize = under.iter().map(Span::width).sum();
        under.push(Span::styled("─".repeat((area.width as usize).saturating_sub(used)), fg(LINE)));
        f.render_widget(Paragraph::new(vec![Line::from(names), Line::from(under)]), area);
        if self.snapshot.port > 0 {
            let port = tr!("porta {} ", "port {} ", self.snapshot.port);
            let w = port.chars().count() as u16;
            if used as u16 + w < area.width {
                f.render_widget(Span::styled(port, fg(DIM)), Rect { x: area.right() - w, width: w, height: 1, ..area });
            }
        }
    }

    fn draw_console(&mut self, f: &mut Frame, area: Rect) {
        let side = area.width >= 96;
        let [log, side_area] = Layout::horizontal([Constraint::Min(1), Constraint::Length(if side { SIDE } else { 0 })]).areas(area);
        let (width, height) = (log.width.saturating_sub(2) as usize, log.height as usize);
        // from the last one up, until it fills
        (self.page, self.columns, self.log) = (height, width, log);
        let want = height.saturating_add(self.scroll);
        let mut rows: Vec<Line> = Vec::new();
        for e in self.lines.iter().rev().filter(|e| self.shows(e)) {
            let mut r = entry::wrap(e.spans(), width, 10);
            r.reverse();
            rows.extend(r);
            if rows.len() >= want {
                break;
            }
        }
        self.scroll = self.scroll.min(rows.len().saturating_sub(height));
        let mut shown: Vec<Line> = rows.into_iter().skip(self.scroll).take(height).collect();
        shown.reverse();
        // the first lines stand right above the command line, where the next ones come
        let inside = Rect { x: log.x + 1, width: width as u16, y: log.bottom() - shown.len() as u16, height: shown.len() as u16 };
        f.render_widget(Paragraph::new(shown), inside);
        if self.scroll > 0 {
            let text = tr!(" {} linhas abaixo, PgDn desce ", " {} lines below, PgDn goes down ", self.scroll);
            let w = text.chars().count() as u16;
            let at = Rect { x: log.right().saturating_sub(w + 1), y: log.bottom() - 1, width: w.min(log.width), height: 1 };
            f.render_widget(Clear, at);
            f.render_widget(Span::styled(text, Style::new().fg(ratatui::style::Color::Indexed(16)).bg(WARN)), at);
        }
        self.draw_bar(f, log);
        if side {
            self.draw_side(f, side_area);
        }
    }

    /// Where in all the lines these ones are; nothing when they all fit.
    fn draw_bar(&self, f: &mut Frame, log: Rect) {
        let height = log.height as usize;
        // wrapping every line on each draw would cost more than the bar is worth: a line counts as a row
        let all = self.lines.iter().filter(|e| self.shows(e)).count().max(self.scroll + height);
        if all <= height || height < 3 {
            return;
        }
        let size = (height * height / all).clamp(1, height - 1);
        let above = (height - size) - (height - size) * self.scroll / (all - height);
        for y in 0..height {
            let on = (above..above + size).contains(&y);
            let at = Rect { x: log.right() - 1, y: log.y + y as u16, width: 1, height: 1 };
            f.render_widget(Span::styled(if on { "█" } else { "│" }, fg(if on { SOFT } else { LINE })), at);
        }
    }

    fn draw_side(&self, f: &mut Frame, area: Rect) {
        let s = &self.snapshot;
        for y in area.top()..area.bottom() {
            f.render_widget(Span::styled("│", fg(LINE)), Rect { x: area.x, y, width: 1, height: 1 });
        }
        let area = Rect { x: area.x + 2, width: area.width - 3, ..area };
        let wide = area.width as usize;
        let graph = if area.height >= 16 { 6 } else { 0 };
        let [graph_area, lists] = Layout::vertical([Constraint::Length(graph), Constraint::Min(1)]).areas(area);
        if graph > 0 {
            f.render_widget(two(tr!("Tempo do tick", "Tick time"), fg(SOFT), tr!("pior {} ms", "worst {} ms", number(s.worst, 0)), fg(DIM), wide), Rect { height: 1, ..graph_area });
            let last = || s.history.iter().rev().take(wide).rev();
            // 3 ms at least: a quiet server looks quiet, but with a line that says it is alive
            let top = (last().copied().fold(3.0, f32::max) * 100.0) as u64;
            let bars: Vec<u64> = last().map(|v| ((v * 100.0) as u64).max(top / 24 + 1)).collect();
            let at = Rect { y: graph_area.y + 1, height: 3, ..graph_area };
            let net = format!("↓ {} KB/s   ↑ {} KB/s", number(s.kb_in, 0), number(s.kb_out, 0));
            f.render_widget(Span::styled(net, fg(DIM)), Rect { y: graph_area.y + 4, height: 1, ..graph_area });
            f.render_widget(Sparkline::default().data(bars).max(top).style(fg(style::of_tick(s.tick))), at);
        }
        let worlds: Vec<_> = s.worlds.iter().filter(|w| w.open).collect();
        let for_worlds = (worlds.len() + 2).min(lists.height as usize / 2).max(3);
        let room = (lists.height as usize).saturating_sub(for_worlds + 1);
        let mut rows = vec![two(tr!("Jogadores", "Players"), bold(INK), s.players.len().to_string(), fg(SOFT), wide)];
        if s.players.is_empty() {
            rows.push(Line::styled(tr!("ninguém ainda", "nobody yet"), fg(DIM)));
        }
        let fits = if s.players.len() < room { room } else { room.saturating_sub(2) };
        for p in s.players.iter().take(fits) {
            let ping = p.ping.map_or(String::new(), |v| format!("{v:.0} ms"));
            rows.push(two(p.name.clone(), fg(JOIN), ping, fg(style::of_ping(p.ping.unwrap_or(0.0))), wide));
        }
        if s.players.len() > fits {
            rows.push(Line::styled(tr!("e mais {}", "and {} more", s.players.len() - fits), fg(DIM)));
        }
        rows.push(Line::raw(""));
        rows.push(two(tr!("Mundos", "Worlds"), bold(INK), worlds.len().to_string(), fg(SOFT), wide));
        for w in worlds.iter().take(for_worlds.saturating_sub(1)) {
            rows.push(two(w.folder.clone(), fg(INK), if w.players > 0 { w.players.to_string() } else { "-".into() }, fg(SOFT), wide));
        }
        f.render_widget(Paragraph::new(rows), lists);
    }

    fn draw_players(&self, f: &mut Frame, area: Rect) {
        let rows = self.snapshot.players.iter().map(|p| {
            vec![
                Span::styled(p.name.clone(), fg(JOIN)),
                match p.ping {
                    Some(v) => Span::styled(format!("{v:.0} ms"), fg(style::of_ping(v))),
                    None => Span::styled("-", fg(DIM)),
                },
                Span::styled(p.world.clone(), fg(INK)),
                Span::styled(p.device, fg(SOFT)),
                Span::styled(p.mode.clone(), fg(SOFT)),
                Span::styled(time_of(p.minutes * 60), fg(SOFT)),
                Span::styled(if p.op { tr!("operador", "operator") } else { String::new() }, fg(WARN)),
            ]
        });
        let heads = [tr!("Nome", "Name"), "Ping".into(), tr!("Mundo", "World"), tr!("Aparelho", "Device"), tr!("Modo", "Mode"), tr!("Aqui há", "Here for"), String::new()];
        self.table(f, area, &heads, &[24, 8, 20, 16, 14, 12, 10], rows.collect(), &tr!("Ninguém no servidor agora. Quem entrar aparece aqui.", "Nobody is playing now. Whoever joins shows up here."));
    }

    fn draw_worlds(&self, f: &mut Frame, area: Rect) {
        let rows = self.snapshot.worlds.iter().map(|w| {
            let c = if w.open { INK } else { DIM };
            let n = |v: String| Span::styled(if w.open { v } else { "-".into() }, fg(if w.open { SOFT } else { DIM }));
            vec![
                Span::styled(w.folder.clone(), if w.open { bold(c) } else { fg(c) }),
                match (w.open, w.default) {
                    (true, true) => Span::styled(tr!("inicial", "default"), fg(OK)),
                    (true, false) => Span::styled(tr!("aberto", "open"), fg(OK)),
                    _ => Span::styled(tr!("fechado", "closed"), fg(DIM)),
                },
                n(w.players.to_string()),
                n(w.chunks.to_string()),
                n(format!("{:.0} MB", w.mb)),
            ]
        });
        let heads = [tr!("Mundo", "World"), tr!("Estado", "State"), tr!("Jogadores", "Players"), "Chunks".into(), tr!("Memória", "Memory")];
        self.table(f, area, &heads, &[34, 12, 12, 10, 10], rows.collect(), "");
    }

    /// A list with one line in use, that follows it when it does not fit.
    fn table(&self, f: &mut Frame, area: Rect, heads: &[String], widths: &[usize], rows: Vec<Vec<Span>>, nothing: &str) {
        let area = Rect { x: area.x + 1, width: area.width.saturating_sub(2), ..area };
        // the columns at the end go first when the window is narrow
        let mut used = 2;
        let fit = widths.iter().take_while(|w| { used += **w; used <= area.width as usize + 6 }).count().max(1);
        let cell = |s: &Span, w: usize| Span::styled(padded(&s.content, w), s.style);
        let head = heads.iter().zip(widths).take(fit).map(|(h, w)| Span::styled(padded(h, *w), fg(DIM)));
        let mut out = vec![Line::from([vec![Span::raw("  ")], head.collect()].concat())];
        if rows.is_empty() {
            out.push(Line::styled(format!("  {nothing}"), fg(SOFT)));
        }
        let (at, height) = (self.at(), (area.height as usize).saturating_sub(1).max(1));
        let first = (at + 1).saturating_sub(height);
        for (i, r) in rows.iter().enumerate().skip(first).take(height) {
            let mark = if i == at { Span::styled("❯ ", bold(OK)) } else { Span::raw("  ") };
            out.push(row(Line::from([vec![mark], r.iter().zip(widths).take(fit).map(|(s, w)| cell(s, *w)).collect()].concat()), i == at, area.width));
        }
        f.render_widget(Paragraph::new(out), area);
    }

    fn draw_plugins(&self, f: &mut Frame, area: Rect) {
        let area = Rect { x: area.x + 1, width: area.width.saturating_sub(2), ..area };
        let s = &self.snapshot;
        if s.plugins.is_empty() {
            let text = tr!(
                "Nenhum plugin ainda. Eles ficam na pasta plugins; reload liga os novos sem reiniciar.",
                "No plugins yet. They live in the plugins folder; reload turns new ones on without a restart."
            );
            return f.render_widget(Paragraph::new(text).style(fg(SOFT)), area);
        }
        let at = self.at();
        let chosen = &s.plugins[at];
        // the events of the chosen one stay in sight
        let events = (chosen.events.len().max(1) + 3).min(area.height as usize / 2);
        let [list, under] = Layout::vertical([Constraint::Min(2), Constraint::Length(events as u16)]).areas(area);
        let bar = (area.width as usize).saturating_sub(76).clamp(8, 40);
        let mut out = vec![Line::styled(tr!("  Quanto cada plugin gasta de um tick de 50 ms (último minuto)", "  What each plugin takes of a tick of 50 ms (last minute)"), fg(DIM))];
        let height = (list.height as usize).saturating_sub(1).max(1);
        for (i, p) in s.plugins.iter().enumerate().skip((at + 1).saturating_sub(height)).take(height) {
            let mark = if i == at { Span::styled("❯ ", bold(OK)) } else { Span::raw("  ") };
            let mut line = vec![mark, Span::styled(padded(&p.name, 22), if p.enabled { fg(PLUGIN) } else { fg(DIM) })];
            if p.enabled {
                line.extend(meter(&p.all, bar));
                line.push(Span::styled(tr!("  v{}", "  v{}", p.version), fg(DIM)));
            } else {
                line.push(Span::styled(tr!("desligado", "disabled"), fg(DIM)));
            }
            out.push(row(Line::from(line), i == at, list.width));
        }
        f.render_widget(Paragraph::new(out), list);

        let mut out = vec![rule(under.width), Line::from(vec![Span::styled(format!("  {}", chosen.name), bold(PLUGIN)), Span::styled(tr!(": eventos que mais gastam", ": the events that take the most"), fg(SOFT))])];
        if chosen.events.is_empty() {
            out.push(Line::styled(tr!("  nenhum evento no último minuto", "  no events in the last minute"), fg(DIM)));
        }
        for e in &chosen.events {
            out.push(Line::from([vec![Span::raw("  "), Span::styled(padded(&format!("on_{}", e.name), 22), fg(INK))], meter(e, bar)].concat()));
        }
        f.render_widget(Paragraph::new(out), under);
    }

    fn draw_command(&self, f: &mut Frame, area: Rect) {
        let i = &self.input;
        let room = (area.width as usize).saturating_sub(4);
        // a long line shows the end, where one types
        let before: String = i.text.chars().take(i.cursor).collect();
        let mut from = 0;
        while Span::raw(before.chars().skip(from).collect::<String>()).width() > room {
            from += 1;
        }
        let shown: String = i.text.chars().skip(from).collect();
        let mut spans = vec![Span::styled(" ❯ ", bold(JOIN))];
        if i.text.is_empty() {
            spans.push(Span::styled(tr!("digite um comando", "type a command"), fg(DIM)));
        } else {
            spans.push(Span::styled(shown, fg(INK)));
            spans.push(Span::styled(i.suggestion(&self.snapshot).unwrap_or_default(), fg(DIM)));
            let usage = complete::usage(&i.text, &self.snapshot);
            if !usage.is_empty() {
                spans.push(Span::styled(format!("   {usage}"), fg(DIM)));
            }
        }
        f.render_widget(Line::from(spans), area);
        let x = Span::raw(before.chars().skip(from).collect::<String>()).width() as u16;
        if self.menu.is_none() {
            f.set_cursor_position(Position::new((area.x + 3 + x).min(area.right() - 1), area.y));
        }
    }

    fn draw_help(&self, f: &mut Frame, area: Rect) {
        if self.asked_to_stop.is_some() {
            let text = tr!(" Ctrl+C de novo desliga o servidor (tudo é salvo antes) ", " Ctrl+C again turns the server off (everything is saved first) ");
            return f.render_widget(Span::styled(text, Style::new().fg(ratatui::style::Color::Indexed(16)).bg(WARN)), area);
        }
        let mut keys: Vec<(&str, String)> = Vec::new();
        if self.menu.is_some() {
            keys.extend([("↑↓", tr!("escolher", "choose")), ("Enter", tr!("fazer", "do it")), ("Esc", tr!("voltar", "back"))]);
        } else if !self.input.text.is_empty() {
            keys.extend([("Tab", tr!("completar", "complete")), ("Enter", tr!("enviar", "send")), ("Esc", tr!("apagar", "clear"))]);
        } else {
            if self.tab == Tab::Console {
                keys.extend([("↑", tr!("comando anterior", "last command")), ("PgUp", tr!("subir (ou a roda do mouse)", "go up (or the mouse wheel)"))]);
                let details = if self.details { tr!("esconder detalhes", "hide details") } else { tr!("mostrar detalhes", "show details") };
                keys.push(("F5", details));
                keys.push(("F6", if self.mouse { tr!("copiar com o mouse", "copy with the mouse") } else { tr!("rolar com o mouse", "scroll with the mouse") }));
            } else {
                keys.extend([("↑↓", tr!("escolher", "choose")), ("Enter", tr!("opções", "options"))]);
            }
            keys.extend([("Tab", tr!("próxima aba", "next tab")), ("Ctrl+C", tr!("desligar", "turn off"))]);
        }
        let mut spans = vec![Span::raw(" ")];
        for (k, what) in keys {
            spans.push(Span::styled(k.to_string(), fg(SOFT)));
            spans.push(Span::styled(format!(" {what}   "), fg(DIM)));
        }
        f.render_widget(Line::from(spans), area);
    }
}

/// A name with spaces is one argument.
fn quoted(name: &str) -> String {
    if name.contains(' ') { format!("\"{name}\"") } else { name.to_string() }
}

/// A line of a list; the one in use has a background of its own, up to the edge.
fn row(mut line: Line<'static>, chosen: bool, width: u16) -> Line<'static> {
    if !chosen {
        return line;
    }
    line.push_span(" ".repeat((width as usize).saturating_sub(line.width())));
    line.style(Style::new().bg(ratatui::style::Color::Indexed(236)))
}

fn rule(width: u16) -> Line<'static> {
    Line::styled("─".repeat(width as usize), fg(LINE))
}

/// Cut or filled to `width`, with a space at the end.
fn padded(text: &str, width: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = Span::raw(c.to_string()).width();
        if used + w + 1 > width {
            out.pop();
            out.push('…');
            break;
        }
        out.push(c);
        used += w;
    }
    let used = Span::raw(out.as_str()).width();
    out + &" ".repeat(width.saturating_sub(used))
}

/// Something on the left and something on the right.
fn two(left: String, a: Style, right: String, b: Style, width: usize) -> Line<'static> {
    let w = Span::raw(right.as_str()).width();
    Line::from(vec![Span::styled(padded(&left, width.saturating_sub(w)), a), Span::styled(right, b)])
}

/// A bar of how much of 5 ms something takes: what fills it is a problem.
fn meter(e: &EventRow, width: usize) -> Vec<Span<'static>> {
    let c = style::of_plugin(e.each);
    let eighths = ((e.each / 5.0).min(1.0) * width as f32 * 8.0).round() as usize;
    let eighths = if e.each > 0.0 { eighths.max(1) } else { 0 };
    let mut bar = "█".repeat(eighths / 8);
    if eighths % 8 > 0 {
        bar.push(['▏', '▎', '▍', '▌', '▋', '▊', '▉'][eighths % 8 - 1]);
    }
    let blank = width - bar.chars().count();
    vec![
        Span::styled(bar, fg(c)),
        Span::styled("·".repeat(blank), fg(LINE)),
        Span::styled(format!("{:>8} ms", number(e.each, 2)), bold(c)),
        Span::styled(padded(&tr!("  pior {} ms", "  worst {} ms", number(e.worst, 1)), 17), fg(if e.worst >= 50.0 { BAD } else { SOFT })),
        Span::styled(format!("{:>7}/s", number(e.per_second, 1)), fg(DIM)),
    ]
}

/// "2 h 14 min"
pub fn time_of(secs: u64) -> String {
    let (d, h, m) = (secs / 86400, secs / 3600 % 24, secs / 60 % 60);
    match (d, h) {
        (0, 0) => format!("{m} min"),
        (0, _) => format!("{h} h {m:02} min"),
        _ => format!("{d} d {h} h"),
    }
}

fn draw_menu(f: &mut Frame, body: Rect, m: &Menu) {
    let wide = m.actions.iter().map(|a| a.name.chars().count()).max().unwrap_or(0).max(m.title.chars().count() + 2).max(22) as u16 + 6;
    let (w, h) = (wide.min(body.width), (m.actions.len() as u16 + 2).min(body.height));
    let at = Rect { x: body.x + (body.width - w) / 2, y: body.y + (body.height - h) / 2, width: w, height: h };
    f.render_widget(Clear, at);
    let block = Block::bordered().border_type(BorderType::Rounded).border_style(fg(OK)).title(Span::styled(format!(" {} ", m.title), bold(INK)));
    let rows: Vec<Line> = m
        .actions
        .iter()
        .enumerate()
        .skip((m.at + 1).saturating_sub(h.saturating_sub(2).max(1) as usize))
        .map(|(i, a)| if i == m.at { Line::styled(format!(" ❯ {}", a.name), bold(OK)) } else { Line::styled(format!("   {}", a.name), fg(INK)) })
        .collect();
    f.render_widget(Paragraph::new(rows).block(block), at);
}

#[cfg(test)]
mod tests {
    use super::super::{PlayerRow, WorldRow, complete};
    use super::*;
    use ratatui::backend::TestBackend;

    fn with(players: &[&str]) -> Arc<Snapshot> {
        let players = players.iter().map(|n| PlayerRow { name: n.to_string(), world: "lobby".into(), ..Default::default() }).collect();
        let worlds = vec![WorldRow { folder: "lobby".into(), open: true, default: true, ..Default::default() }, WorldRow { folder: "ilha".into(), ..Default::default() }];
        Arc::new(Snapshot { name: "Teste".into(), port: 19132, max: 20, tps: 20.0, players, worlds, ..complete::tests::snapshot() })
    }

    fn press(p: &mut Panel, code: KeyCode) {
        p.key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn screen(p: &mut Panel, w: u16, h: u16) -> String {
        let mut t = ratatui::Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| p.draw(f)).unwrap();
        t.backend().to_string()
    }

    #[test]
    fn the_choice_follows_the_name_and_the_menu_uses_it() {
        let mut p = Panel::default();
        p.renew(with(&["Bia", "Caio"]));
        press(&mut p, KeyCode::F(2));
        press(&mut p, KeyCode::Down);
        p.renew(with(&["Ana", "Bia", "Caio D"]));
        // Caio left and somebody else took that line: the choice only moves with the same name
        p.renew(with(&["Ana", "Bia"]));
        assert_eq!(p.at(), 1);
        p.renew(with(&["Bia", "Zeca"]));
        assert_eq!(p.at(), 0);
        press(&mut p, KeyCode::Enter);
        for _ in 0..3 {
            press(&mut p, KeyCode::Down);
        }
        press(&mut p, KeyCode::Enter);
        assert_eq!((p.input.text.as_str(), p.out.len()), ("kick Bia ", 0), "it waits to be confirmed");
        press(&mut p, KeyCode::Enter);
        assert_eq!(p.out, ["kick Bia"]);
    }

    #[test]
    fn typing_works_in_every_tab_and_every_size_draws() {
        let mut p = Panel::default();
        p.renew(with(&["Bia"]));
        for tab in 1..=4 {
            press(&mut p, KeyCode::F(tab));
            for c in "stop".chars() {
                press(&mut p, KeyCode::Char(c));
            }
            press(&mut p, KeyCode::Enter);
            for (w, h) in [(200, 50), (80, 24), (60, 12), (31, 7), (10, 3)] {
                screen(&mut p, w, h);
            }
        }
        assert_eq!(p.out, ["stop"; 4]);
        assert!(screen(&mut p, 100, 24).contains("ilha"));
    }

    #[test]
    fn old_lines_can_be_read_in_any_size() {
        let lines: std::collections::VecDeque<Entry> = (0..300).map(|i| Entry::new("10:00:00".into(), &format!("[T] numero {i} fim"), false)).collect();
        for (w, h) in [(200, 50), (80, 24), (60, 12), (34, 7)] {
            let mut p = Panel::default();
            p.news(&lines, 300);
            assert!(screen(&mut p, w, h).contains("numero 299 "), "{w}x{h}");
            let wheel = |p: &mut Panel, kind| p.mouse(MouseEvent { kind, column: 1, row: 3, modifiers: KeyModifiers::NONE });
            wheel(&mut p, MouseEventKind::ScrollUp);
            assert!(!screen(&mut p, w, h).contains("numero 299 "), "{w}x{h}");
            press(&mut p, KeyCode::Home);
            assert!(screen(&mut p, w, h).contains("numero 0 "), "{w}x{h}");
            // every line goes by, page by page
            let mut seen = std::collections::BTreeSet::new();
            loop {
                let s = screen(&mut p, w, h);
                seen.extend((0..300).filter(|i| s.contains(&format!("numero {i} "))));
                if p.scroll == 0 {
                    break;
                }
                press(&mut p, KeyCode::PageDown);
            }
            assert_eq!((seen.len(), p.scroll), (300, 0), "{w}x{h}");
            // the bar, dragged to the top and back
            let x = p.log.right() - 1;
            let at = |p: &mut Panel, kind, row| p.mouse(MouseEvent { kind, column: x, row, modifiers: KeyModifiers::NONE });
            let (top, bottom) = (p.log.y, p.log.bottom() - 1);
            if bottom > top {
                at(&mut p, MouseEventKind::Down(MouseButton::Left), bottom);
                at(&mut p, MouseEventKind::Drag(MouseButton::Left), top);
                assert!(screen(&mut p, w, h).contains("numero 0 "), "{w}x{h}");
                at(&mut p, MouseEventKind::Drag(MouseButton::Left), bottom);
                at(&mut p, MouseEventKind::Up(MouseButton::Left), bottom);
                assert!(screen(&mut p, w, h).contains("numero 299 "), "{w}x{h}");
            }
        }
    }

    #[test]
    fn a_click_opens_the_tab() {
        let mut p = Panel::default();
        p.renew(with(&["Bia"]));
        screen(&mut p, 80, 24);
        p.mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: 18, row: 1, modifiers: KeyModifiers::NONE });
        assert_eq!(p.tab, Tab::Players);
    }

    #[test]
    fn ctrl_c_has_to_be_pressed_twice() {
        let mut p = Panel::default();
        let c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        p.key(c);
        press(&mut p, KeyCode::Char('a'));
        p.key(c);
        assert!(!p.quit);
        p.key(c);
        assert!(p.quit);
    }
}
