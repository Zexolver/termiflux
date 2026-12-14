//! termiflux: a lightweight terminal client for Fluxer.

mod api;
mod app;
mod captcha;
mod chat;
mod config;
mod demo;
mod gateway;
mod markdown;
mod model;
mod net;
mod pictures;
mod plugins;
mod question;
mod session;
mod settings;
mod shortcut;
mod signin;

use std::time::Duration;

use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event, KeyEventKind,
};

const USAGE: &str = "\
termiflux - a lightweight terminal client for Fluxer

Usage: termiflux [options]   (or `tif`, if the shortcut was made)

Options:
      --setup       ask the first-run questions again

Environment:
  TERMIFLUX_DEMO=1        try termiflux with made-up servers and messages (no account)
  TERMIFLUX_CONFIG_DIR    where settings and the session are kept
  TERMIFLUX_READ_ONLY=1   send Fluxer nothing but reads (for testing on a real account)
  -h, --help        show this help
  -V, --version     show the version

Settings are kept in the platform's config folder (or $TERMIFLUX_CONFIG_DIR).";

fn main() {
    let mut setup = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--setup" => setup = true,
            "-h" | "--help" => return println!("{USAGE}"),
            "-V" | "--version" => return println!("termiflux {}", env!("CARGO_PKG_VERSION")),
            other => {
                eprintln!("termiflux: unknown option `{other}`\n\n{USAGE}");
                std::process::exit(2);
            }
        }
    }
    let config = match config::Config::load() {
        Ok(config) => config,
        Err(e) => {
            eprintln!("termiflux: can't read the settings: {e}");
            std::process::exit(1);
        }
    };
    if let Err(e) = run(config, setup) {
        eprintln!("termiflux: {e}");
        std::process::exit(1);
    }
}

fn run(config: config::Config, setup: bool) -> std::io::Result<()> {
    let mut terminal = ratatui::init();
    // (Asked once the terminal is in raw mode, before any key is read.)
    let support = pictures::Support::detect();
    let mut app = app::App::new(config, support, setup);
    let _ = crossterm::execute!(std::io::stdout(), EnableMouseCapture, EnableBracketedPaste);
    let mut tick = 0u64;
    let result = (|| {
        let mut dirty = true;
        while !app.quit {
            dirty |= app.poll();
            if dirty {
                terminal.draw(|frame| app.draw(frame))?;
                dirty = false;
            }
            // (Every so often anyway: typing notices run out, times move on.)
            if !crossterm::event::poll(Duration::from_millis(100))? {
                tick += 1;
                dirty |= tick.is_multiple_of(20);
                continue;
            }
            // Every event waiting is taken before drawing again.
            while crossterm::event::poll(Duration::ZERO)? {
                match crossterm::event::read()? {
                    Event::Key(key) if key.kind != KeyEventKind::Release => app.key(key),
                    Event::Mouse(mouse) => app.mouse(mouse),
                    Event::Paste(text) => app.paste(&text),
                    _ => {}
                }
                dirty = true;
            }
        }
        Ok(())
    })();
    let _ = crossterm::execute!(std::io::stdout(), DisableMouseCapture, DisableBracketedPaste);
    ratatui::restore();
    result
}
