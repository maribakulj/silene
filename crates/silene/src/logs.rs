//! What happened, for whoever helps: one file a day, two weeks kept.
//!
//! No address of a visitor, no search, no path (it holds the person's name),
//! no code: a log can be sent to someone without reading it first.

use std::path::Path;

use anyhow::Result;
use tracing::Level;
use tracing_appender::rolling::{RollingFileAppender, Rotation};

use crate::VERSION;
use crate::config::LogLevel;
use crate::instance::create_private_dir;

pub fn start(data: &Path, level: LogLevel) -> Result<()> {
    let folder = data.join("logs");
    create_private_dir(&folder)?;
    let file = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("silene")
        .filename_suffix("log")
        .max_log_files(14)
        .build(folder)?;
    let level = match level {
        LogLevel::Error => Level::ERROR,
        LogLevel::Warn => Level::WARN,
        LogLevel::Info => Level::INFO,
        LogLevel::Debug => Level::DEBUG,
    };
    tracing_subscriber::fmt()
        .with_writer(file)
        .with_ansi(false)
        .with_max_level(level)
        .init();
    // The message of a panic may quote data; its place never does.
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let place = panic.location().map(ToString::to_string);
        tracing::error!(place, "panic");
        print(panic);
    }));
    tracing::info!(version = VERSION, os = std::env::consts::OS, "started");
    Ok(())
}
