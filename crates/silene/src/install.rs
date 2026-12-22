//! How this copy of Silene was installed: it decides how it is updated and
//! how it starts at login.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Install {
    /// The Windows installer: this folder belongs to the person.
    Windows(PathBuf),
    /// A package of the Microsoft Store.
    Store,
    /// This `.app`.
    Mac(PathBuf),
    /// This `.AppImage`.
    AppImage(PathBuf),
    /// A `.deb`, an `.rpm`, a container, or a plain executable: whoever put it
    /// there replaces it.
    System,
}

impl Install {
    pub fn detect() -> Result<Self> {
        let program = std::env::current_exe().context("current_exe")?;
        if is_store_package() {
            return Ok(Self::Store);
        }
        if cfg!(target_os = "linux") {
            // Set by the AppImage runtime, and inherited by its children: only
            // believed when this program lives in the mounted image.
            let inside = std::env::var_os("APPDIR").is_some_and(|dir| program.starts_with(dir));
            let image = std::env::var_os("APPIMAGE").filter(|_| inside);
            return Ok(image.map_or(Self::System, |path| Self::AppImage(path.into())));
        }
        Ok(Self::from_program(&program))
    }

    fn from_program(program: &Path) -> Self {
        let bundle = program
            .ancestors()
            .nth(3)
            .filter(|path| path.extension().is_some_and(|ext| ext == "app"));
        if let Some(bundle) = bundle {
            return Self::Mac(bundle.into());
        }
        match program.parent() {
            Some(folder) if folder.join("unins000.exe").exists() => Self::Windows(folder.into()),
            _ => Self::System,
        }
    }

    /// The name of its file in an update manifest, if Silene may replace it.
    pub fn update_file(&self) -> Option<&'static str> {
        match self {
            Self::Windows(_) => Some("windows-x64"),
            Self::Mac(_) => Some("macos-universal"),
            Self::AppImage(_) => Some("linux-x64-appimage"),
            Self::Store | Self::System => None,
        }
    }

    /// The program to start at login, or from a new version.
    pub fn launcher(&self) -> Result<PathBuf> {
        Ok(match self {
            Self::Windows(folder) => folder.join("silene-desktop.exe"),
            Self::AppImage(path) => path.clone(),
            _ => std::env::current_exe()?,
        })
    }
}

#[cfg(windows)]
fn is_store_package() -> bool {
    windows::ApplicationModel::Package::Current().is_ok()
}

#[cfg(not(windows))]
fn is_store_package() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_a_bundle_and_an_installer_folder() {
        assert_eq!(
            Install::from_program(Path::new("/Applications/Silene.app/Contents/MacOS/silene")),
            Install::Mac("/Applications/Silene.app".into())
        );
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("silene.exe");
        assert_eq!(Install::from_program(&program), Install::System);
        std::fs::write(folder.path().join("unins000.exe"), "").unwrap();
        assert_eq!(
            Install::from_program(&program),
            Install::Windows(folder.path().into())
        );
    }
}
