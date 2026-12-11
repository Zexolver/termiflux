//! termiflux: a lightweight terminal client for Fluxer.

mod api;
mod app;
mod captcha;
mod config;
mod gateway;
mod pictures;
mod question;
mod session;
mod shortcut;
mod signin;

use std::time::Duration;

const USAGE: &str = "\
termiflux - a lightweight terminal client for Fluxer

Usage: termiflux [options]   (or `tif`, if the shortcut was made)

Options:
      --setup       ask the first-run questions again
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
    let result = (|| {
        while !app.quit {
            app.poll();
            terminal.draw(|frame| app.draw(frame))?;
            if crossterm::event::poll(Duration::from_millis(100))?
                && let crossterm::event::Event::Key(key) = crossterm::event::read()?
                && key.kind == crossterm::event::KeyEventKind::Press
            {
                app.key(key);
            }
        }
        Ok(())
    })();
    ratatui::restore();
    result
}
