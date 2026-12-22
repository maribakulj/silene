//! What the Windows menus start: `silene.exe`, without its console window.
//!
//! `silene.exe` stays a console program, so that its commands print and can be
//! waited for.

#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> std::io::Result<()> {
    let program = std::env::current_exe()?.with_file_name("silene.exe");
    let mut command = std::process::Command::new(program);
    command.args(std::env::args_os().skip(1));
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    }
    command.spawn()?;
    Ok(())
}
