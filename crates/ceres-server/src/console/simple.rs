//! The console of always, with everything in colour and two fixed lines under it: how the server is
//! and what is being typed. The lines stay in the terminal's own history. F5 shows the details too.

use super::style::{self, DIM, INK, JOIN, OK, SOFT, bold, fg};
use super::{Snapshot, entry::Kind, input::Input, panel::time_of};
use crate::lang::{number, tr};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::style::{Attribute, Color as Ansi, Print, ResetColor, SetAttribute, SetForegroundColor};
use crossterm::{cursor, queue, terminal};
use ratatui::style::{Color, Modifier};
use ratatui::text::Span;
use std::io::Write;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// One line of coloured text, at the end of what is on the terminal.
pub fn write_line(spans: &[Span]) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    paint(&mut out, spans, usize::MAX)?;
    queue!(out, Print("\r\n"))?;
    out.flush()
}

fn paint(out: &mut impl Write, spans: &[Span], mut room: usize) -> std::io::Result<()> {
    for s in spans {
        if let Some(Color::Indexed(n)) = s.style.fg {
            queue!(out, SetForegroundColor(Ansi::AnsiValue(n)))?;
        }
        if s.style.add_modifier.contains(Modifier::BOLD) {
            queue!(out, SetAttribute(Attribute::Bold))?;
        }
        let mut text = String::new();
        for c in s.content.chars() {
            let w = Span::raw(c.to_string()).width();
            if w > room {
                break;
            }
            room -= w;
            text.push(c);
        }
        queue!(out, Print(text), SetAttribute(Attribute::Reset), ResetColor)?;
    }
    Ok(())
}

/// What fits in `width`, the most important first.
fn status(s: &Snapshot, width: usize) -> Vec<Span<'static>> {
    let mut out = vec![Span::styled(format!(" {}", if s.name.is_empty() { "Occator" } else { &s.name }), bold(OK))];
    if s.port == 0 {
        out.push(Span::styled(tr!("   ligando...", "   starting..."), fg(SOFT)));
        return out;
    }
    let mut full = false;
    let mut add = |n: String, v: String, c| {
        let two = [Span::styled(format!("   {n} "), fg(SOFT)), Span::styled(v, bold(c))];
        full |= out.iter().chain(&two).map(Span::width).sum::<usize>() > width;
        if !full {
            out.extend(two);
        }
    };
    add("TPS".into(), number(s.tps, 1), style::of_tps(s.tps));
    add("Tick".into(), format!("{} ms", number(s.tick, 1)), style::of_tick(s.tick));
    add(tr!("Jogadores", "Players"), format!("{}/{}", s.players.len(), s.max), INK);
    add(tr!("Memória", "Memory"), format!("{:.0} MB", s.memory), INK);
    add("CPU".into(), format!("{:.0}%", s.cpu), INK);
    add(tr!("Porta", "Port"), s.port.to_string(), INK);
    add(tr!("No ar", "Up"), time_of(s.up), INK);
    out
}

pub fn run(tx: &Sender<String>) -> std::io::Result<()> {
    terminal::enable_raw_mode()?;
    let _ = crossterm::execute!(std::io::stdout(), event::EnableBracketedPaste);
    let done = watch(tx);
    let _ = crossterm::execute!(std::io::stdout(), event::DisableBracketedPaste, cursor::Show);
    let _ = terminal::disable_raw_mode();
    done
}

fn watch(tx: &Sender<String>) -> std::io::Result<()> {
    let mut input = Input::default();
    let mut snapshot = std::sync::Arc::new(Snapshot::default());
    let (mut total, mut version, mut stale, mut under) = (0, 0, true, false);
    let mut asked: Option<Instant> = None;
    let mut details = false;
    loop {
        let closing = super::closing();
        let mut new = Vec::new();
        {
            let s = super::shared();
            if s.total != total {
                let n = ((s.total - total) as usize).min(s.lines.len());
                new.extend(s.lines.iter().skip(s.lines.len() - n).filter(|l| details || l.kind != Kind::Detail).map(|l| l.spans()));
                total = s.total;
            }
            if s.version != version {
                version = s.version;
                snapshot = s.snapshot.clone().unwrap_or_default();
                stale = true;
            }
        }
        if asked.is_some_and(|t| t.elapsed() > Duration::from_secs(4)) {
            asked = None;
            stale = true;
        }
        if stale || closing || !new.is_empty() {
            let mut out = std::io::stdout().lock();
            queue!(out, terminal::BeginSynchronizedUpdate, cursor::Hide, Print("\r"))?;
            if under {
                queue!(out, cursor::MoveUp(1))?;
            }
            queue!(out, terminal::Clear(terminal::ClearType::FromCursorDown))?;
            for l in &new {
                paint(&mut out, l, usize::MAX)?;
                queue!(out, Print("\r\n"))?;
            }
            under = !closing;
            if under {
                // one column less: a line that touches the edge would move everything
                let width = terminal::size()?.0.saturating_sub(1) as usize;
                match asked {
                    Some(_) => paint(&mut out, &[Span::styled(tr!(" Ctrl+C de novo desliga o servidor (tudo é salvo antes)", " Ctrl+C again turns the server off (everything is saved first)"), bold(style::WARN))], width)?,
                    None => paint(&mut out, &status(&snapshot, width), width)?,
                }
                queue!(out, Print("\r\n"))?;
                let before: String = input.text.chars().take(input.cursor).collect();
                let mut from = 0;
                while Span::raw(before.chars().skip(from).collect::<String>()).width() + 4 > width {
                    from += 1;
                }
                let hint = if input.text.is_empty() { String::new() } else { super::complete::usage(&input.text, &snapshot) };
                let line = [
                    Span::styled(" ❯ ", bold(JOIN)),
                    Span::styled(input.text.chars().skip(from).collect::<String>(), fg(INK)),
                    Span::styled(input.suggestion(&snapshot).unwrap_or_default(), fg(DIM)),
                    Span::styled(format!("   {hint}"), fg(DIM)),
                ];
                paint(&mut out, &line, width)?;
                let x = 3 + Span::raw(before.chars().skip(from).collect::<String>()).width();
                queue!(out, cursor::MoveToColumn(x as u16), cursor::Show)?;
            }
            queue!(out, terminal::EndSynchronizedUpdate)?;
            out.flush()?;
            stale = false;
        }
        if closing {
            return Ok(());
        }
        let mut wait = Duration::from_millis(60);
        while event::poll(wait)? {
            wait = Duration::ZERO;
            stale = true;
            match event::read()? {
                Event::Paste(text) => input.insert(&text.replace(['\n', '\r'], " ")),
                Event::Key(k) if k.kind != KeyEventKind::Release => match k.code {
                    KeyCode::Char('c' | 'C') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                        if asked.replace(Instant::now()).is_some() {
                            crate::server::SHUTDOWN.store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                    }
                    KeyCode::Enter => {
                        if let Some(line) = input.take() {
                            let _ = tx.send(line);
                        }
                    }
                    KeyCode::Esc => input.set(""),
                    KeyCode::F(5) => {
                        details = !details;
                        let text = if details { tr!("mostrando os detalhes", "showing the details") } else { tr!("escondendo os detalhes", "hiding the details") };
                        super::push(&text, false);
                    }
                    _ => {
                        asked = None;
                        input.key(k, &snapshot);
                    }
                },
                _ => {}
            }
        }
    }
}
