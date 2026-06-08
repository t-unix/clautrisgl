//! clautris·rs — Terminal-Tetris mit Neon-Optik und synthetisiertem Techno-Sound.
//! Rust-Port von clautris.py: gleiche Optik (Truecolor-Halbblöcke), gleicher
//! sich entwickelnder Sound — aber ohne GIL, daher flüssig und knackfrei.

mod audio;
mod game;
mod render;
mod util;

use audio::Synth;
use crossterm::cursor::{Hide, Show};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen};
use game::Game;
use render::Renderer;
use std::io::{stdout, Write};
use std::time::{Duration, Instant};

struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        let mut so = stdout();
        let _ = execute!(so, Show, LeaveAlternateScreen);
        let _ = disable_raw_mode();
    }
}

fn handle(key: KeyEvent, game: &mut Game, synth: Option<&Synth>, r: &mut Renderer) -> bool {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    // --- globale Schalter (jederzeit aktiv) ---
    if let KeyCode::Char(c) = key.code {
        let lc = c.to_ascii_lowercase();
        if lc == 'q' || (lc == 'c' && ctrl) {
            return false;
        }
        match lc {
            'm' => {
                if let Some(s) = synth {
                    s.toggle_mute();
                }
                return true;
            }
            '+' | '=' => {
                if let Some(s) = synth {
                    s.add_volume(0.05);
                }
                return true;
            }
            '-' | '_' => {
                if let Some(s) = synth {
                    s.add_volume(-0.05);
                }
                return true;
            }
            'b' => {
                r.bg_mode = (r.bg_mode + 1) % 3;
                return true;
            }
            'c' => {
                r.palette = (r.palette + 1) % 4;
                return true;
            }
            'g' => {
                r.glow = !r.glow;
                return true;
            }
            _ => {}
        }
    }
    // --- Game Over: jede weitere Taste startet neu ---
    if game.over {
        game.reset(synth);
        return true;
    }
    if let KeyCode::Char(c) = key.code {
        if c.to_ascii_lowercase() == 'p' {
            game.paused = !game.paused;
            return true;
        }
    }
    if game.paused {
        return true;
    }
    // --- Spielzüge ---
    match key.code {
        KeyCode::Left => game.move_(-1, synth),
        KeyCode::Right => game.move_(1, synth),
        KeyCode::Up => game.rotate(synth),
        KeyCode::Down => game.soft(synth),
        KeyCode::Char(' ') => game.hard_drop(synth),
        _ => {}
    }
    true
}

fn run(no_audio: bool) -> std::io::Result<()> {
    let synth = if no_audio { None } else { Synth::new() };
    let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
    let mut r = Renderer::new(cols as usize, rows as usize);
    let mut game = Game::new(util::time_seed());

    enable_raw_mode()?;
    let mut so = stdout();
    execute!(so, EnterAlternateScreen, Hide)?;
    let _guard = Guard;
    so.write_all(b"\x1b[2J")?;
    so.flush()?;

    let frame_dt = Duration::from_micros(16_666); // ~60 fps
    let t0 = Instant::now();
    let mut out = String::new();
    let mut too_small_shown = false;

    'outer: loop {
        let now = Instant::now();

        while event::poll(Duration::from_millis(0))? {
            match event::read()? {
                Event::Key(k) if k.kind != KeyEventKind::Release => {
                    if !handle(k, &mut game, synth.as_ref(), &mut r) {
                        break 'outer;
                    }
                }
                Event::Resize(w, h) => {
                    r.layout(w as usize, h as usize);
                    so.write_all(b"\x1b[2J")?;
                }
                _ => {}
            }
        }

        let (tw, th) = crossterm::terminal::size().unwrap_or((80, 24));
        if (tw as usize) < 50 || (th as usize) < 22 {
            if !too_small_shown {
                let msg = "Terminal zu klein - bitte auf min. 50x24 vergroessern (Q = quit)";
                let cut = msg.len().min(tw as usize);
                let _ = write!(
                    so,
                    "\x1b[2J\x1b[{};1H\x1b[38;2;255;230;0m{}\x1b[0m",
                    (th / 2).max(1),
                    &msg[..cut]
                );
                so.flush()?;
                too_small_shown = true;
            }
            std::thread::sleep(Duration::from_millis(80));
            continue;
        }
        too_small_shown = false;

        if !game.over && !game.paused {
            game.tick(synth.as_ref());
        }
        if game.flash > 0.0 {
            game.flash = (game.flash - 0.08).max(0.0);
        }
        if game.shake > 0.0 {
            game.shake = (game.shake - 0.12).max(0.0);
        }

        let t = now.duration_since(t0).as_secs_f32();
        r.frame(&game, synth.as_ref(), t, &mut out);
        if !out.is_empty() {
            so.write_all(out.as_bytes())?;
            so.flush()?;
        }

        let el = now.elapsed();
        if el < frame_dt {
            std::thread::sleep(frame_dt - el);
        }
    }
    Ok(())
}

fn selftest(no_audio: bool) {
    println!("clautris-rs selftest");
    let synth = if no_audio { None } else { Synth::new() };
    println!("  audio enabled: {}", synth.is_some());
    let mut r = Renderer::new(100, 44);
    println!("  layout: cols={} rows={}", r.cols, r.rows);
    let mut game = Game::new(util::time_seed());

    game.move_(-1, synth.as_ref());
    game.rotate(synth.as_ref());
    game.hard_drop(synth.as_ref());
    if let Some(s) = synth.as_ref() {
        s.sfx_clear(4);
        s.sfx_levelup();
    }

    let mut out = String::new();
    let t = Instant::now();
    let mut first = 0usize;
    let mut total = 0usize;
    let n = 60;
    for f in 0..n {
        r.frame(&game, synth.as_ref(), f as f32 * 0.05, &mut out);
        if f == 0 {
            first = out.len();
        }
        total += out.len();
    }
    let el = t.elapsed().as_secs_f64();
    println!(
        "  rendered {} frames in {:.1} ms ({:.0} fps), frame0={} B, avg={} B",
        n,
        el * 1000.0,
        n as f64 / el,
        first,
        total / n
    );
    if synth.is_some() {
        println!("  playing ~1.2s of audio...");
        std::thread::sleep(Duration::from_millis(1200));
    }
    println!("  OK");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let no_audio = args.iter().any(|a| a == "--no-audio");
    if args.iter().any(|a| a == "--selftest") {
        selftest(no_audio);
        return;
    }
    if let Err(e) = run(no_audio) {
        eprintln!("error: {e}");
    }
}
