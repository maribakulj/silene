//! Starting with the session, without opening the browser. Off until asked.

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::install::Install;

/// What the system runs when the session opens.
pub struct AtLogin {
    install: Install,
    program: PathBuf,
    arguments: Vec<String>,
}

impl AtLogin {
    /// `data` when it is not the default folder.
    pub fn new(install: Install, data: Option<&Path>) -> Result<Self> {
        let mut arguments = vec!["--background".to_owned()];
        if let Some(data) = data {
            arguments.extend(["--data".into(), data.display().to_string()]);
        }
        Ok(Self {
            program: install.launcher()?,
            install,
            arguments,
        })
    }

    pub fn set(&self, wanted: bool) -> Result<()> {
        if self.is_set() == wanted {
            return Ok(());
        }
        match (&self.install, wanted) {
            (Install::Store, _) => store::set(wanted),
            (_, true) => system::enable(&self.program, &self.arguments),
            (_, false) => system::disable(),
        }
    }

    pub fn is_set(&self) -> bool {
        match self.install {
            Install::Store => store::is_set(),
            _ => system::is_enabled(),
        }
    }
}

#[cfg(windows)]
mod system {
    use std::path::Path;

    use anyhow::Result;
    use windows_registry::CURRENT_USER;

    /// The uninstaller removes this value too.
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Silene";

    pub fn enable(program: &Path, arguments: &[String]) -> Result<()> {
        let mut command = format!("\"{}\"", program.display());
        for argument in arguments {
            command.push_str(&format!(" \"{argument}\""));
        }
        Ok(CURRENT_USER.create(KEY)?.set_string(NAME, command)?)
    }

    pub fn disable() -> Result<()> {
        Ok(CURRENT_USER.create(KEY)?.remove_value(NAME)?)
    }

    pub fn is_enabled() -> bool {
        CURRENT_USER
            .open(KEY)
            .is_ok_and(|key| key.get_string(NAME).is_ok())
    }
}

#[cfg(windows)]
mod store {
    use anyhow::{Result, ensure};
    use windows::ApplicationModel::{StartupTask, StartupTaskState};
    use windows::core::HSTRING;

    use crate::say;

    /// The same name is in `packaging/windows/AppxManifest.xml`.
    fn task() -> Result<StartupTask> {
        Ok(StartupTask::GetAsync(&HSTRING::from("SileneAtLogin"))?.join()?)
    }

    pub fn set(wanted: bool) -> Result<()> {
        let task = task()?;
        if !wanted {
            return Ok(task.Disable()?);
        }
        // Windows refuses once the person has turned it off in the Task Manager.
        let state = task.RequestEnableAsync()?.join()?;
        ensure!(
            state == StartupTaskState::Enabled,
            say!(
                "Windows a refusé : autorisez Silene dans Paramètres, Applications, Démarrage.",
                "Windows refused: allow Silene in Settings, Apps, Startup."
            )
        );
        Ok(())
    }

    pub fn is_set() -> bool {
        task()
            .and_then(|task| Ok(task.State()?))
            .is_ok_and(|state| state == StartupTaskState::Enabled)
    }
}

#[cfg(not(windows))]
mod store {
    use anyhow::Result;

    pub fn set(_: bool) -> Result<()> {
        Ok(())
    }

    pub fn is_set() -> bool {
        false
    }
}

#[cfg(not(windows))]
mod system {
    use std::fs;
    use std::path::{Path, PathBuf};

    use anyhow::{Context, Result};

    use crate::config::write_whole;

    fn file() -> Option<PathBuf> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        Some(if cfg!(target_os = "macos") {
            home.join("Library/LaunchAgents/io.github.maribakulj.silene.plist")
        } else {
            std::env::var_os("XDG_CONFIG_HOME")
                .map_or_else(|| home.join(".config"), PathBuf::from)
                .join("autostart/silene.desktop")
        })
    }

    pub fn enable(program: &Path, arguments: &[String]) -> Result<()> {
        let file = file().context("HOME")?;
        fs::create_dir_all(file.parent().context("HOME")?)?;
        let command: Vec<&str> = std::iter::once(program.to_str().context("UTF-8")?)
            .chain(arguments.iter().map(String::as_str))
            .collect();
        let text = if cfg!(target_os = "macos") {
            launch_agent(&command)
        } else {
            desktop_entry(&command)
        };
        write_whole(&file, text.as_bytes())
    }

    pub fn disable() -> Result<()> {
        Ok(fs::remove_file(file().context("HOME")?)?)
    }

    pub fn is_enabled() -> bool {
        file().is_some_and(|file| file.exists())
    }

    pub fn launch_agent(command: &[&str]) -> String {
        let arguments: String = command
            .iter()
            .map(|part| {
                let part = part.replace('&', "&amp;").replace('<', "&lt;");
                format!("    <string>{part}</string>\n")
            })
            .collect();
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>io.github.maribakulj.silene</string>
  <key>AssociatedBundleIdentifiers</key>
  <string>io.github.maribakulj.silene</string>
  <key>ProgramArguments</key>
  <array>
{arguments}  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>ProcessType</key>
  <string>Interactive</string>
</dict>
</plist>
"#
        )
    }

    /// Quoted twice: once for the command, once for the file that holds it.
    pub fn desktop_entry(command: &[&str]) -> String {
        // Ignored by the desktop once the program has been uninstalled.
        let program = command
            .first()
            .copied()
            .unwrap_or_default()
            .replace('\\', r"\\");
        let command: Vec<String> = command
            .iter()
            .map(|part| {
                let mut quoted = String::from("\"");
                for letter in part.chars() {
                    match letter {
                        '\\' => quoted.push_str(r"\\\\"),
                        '"' | '`' | '$' => quoted.extend([r"\\", &letter.to_string()]),
                        '%' => quoted.push_str("%%"),
                        _ => quoted.push(letter),
                    }
                }
                quoted.push('"');
                quoted
            })
            .collect();
        format!(
            "[Desktop Entry]\nType=Application\nName=Silene\nIcon=io.github.maribakulj.silene\nTryExec={program}\nExec={}\nX-GNOME-Autostart-enabled=true\n",
            command.join(" ")
        )
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::system::{desktop_entry, launch_agent};

    #[test]
    fn a_strange_path_stays_one_argument() {
        let entry = desktop_entry(&["/home/a b/100%/$x", "--background"]);
        assert!(entry.contains(r#"Exec="/home/a b/100%%/\\$x" "--background""#));
        let agent = launch_agent(&["/Users/a&b/silene"]);
        assert!(agent.contains("<string>/Users/a&amp;b/silene</string>"));
    }
}
