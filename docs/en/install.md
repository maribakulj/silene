# Installing Silene

*[En français](../installer.md)*

Silene installs like any other program, without an administrator password on Windows. It then works without an Internet connection, except to read a catalogue kept elsewhere.

**Today, Silene is a trial version.** Once it is installed, follow [the guide](guide/README.md) to publish your catalogue.

## The warning, the first time

Windows and macOS warn you when a program does not carry the signature of a publisher they know. That signature costs money and needs accounts the project has not opened yet. **The warning is therefore normal for now. But it is right about one thing: nothing on your screen proves that the file really comes from us.**

Before you go past it:

1. download Silene only from [the project's releases page](https://github.com/maribakulj/silene-r/releases);
2. if your institution has an IT department, ask them first. They can compare the SHA-256 checksum of the file with the one on that page.

If in doubt, wait for the signed version.

## Windows 10 and 11

1. Open the file `silene-…-windows-x64.exe`.
2. A blue screen says "Windows protected your PC". Click **More info**, then **Run anyway**.
3. Click **Install**, then **Finish**.

Silene opens in your browser. Its icon, a pink flower on green, sits near the clock. Windows sometimes puts it behind the small **^** arrow. To come back later: Start menu, **Silene**.

## Mac

You need macOS 11 or later. The same file suits every Mac.

1. Open the file `silene-…-macos-universal.dmg`.
2. Drag **Silene** onto the **Applications** folder next to it. This step matters: opened from the image, Silene could not update itself.
3. In Applications, open Silene. macOS refuses, and only offers to close.
4. Open **System Settings**, **Privacy & Security**. At the bottom, next to Silene's name, click **Open Anyway**, then confirm.

Silene opens in your browser. Its icon, a flower, sits in the bar at the top of the screen, not in the Dock.

## Linux

Take the file for your system, then open it: the software centre offers to install it.

| Your system | File |
|---|---|
| Debian 12 or later, Ubuntu 22.04 or later, Linux Mint | `.deb` |
| Fedora, Red Hat, Rocky, openSUSE | `.rpm` |
| Another one, or no administrator rights | `.AppImage` |

The AppImage is not installed. Put it where you like, right-click it, **Properties**, allow it to run, then open it.

Some desktops, GNOME among them, show no icon near the clock. This does no harm: to come back to Silene, open it again. The **Stop Silene** button is in **Maintenance**.

## Every day

**The page is protected.** It only opens from Silene itself. A bookmark, or the address copied into another browser, shows "This page is protected": open Silene as a program.

**The page did not open?** Silene then shows a message with the address and a code. Copy the address into your browser, then give the code.

**Closing the page does not stop Silene.** To stop it, choose **Quit Silene** in the icon's menu, or **Stop Silene** in **Maintenance**.

**Starting by itself.** Click **Start by itself** on the page, or tick the box in the icon's menu. Silene then starts when your session opens, without opening the browser.

## Updating

**For now**, Silene does not look for new versions: the project does not have the key to know them by yet. Download them yourself and install them the way you did the first time; your data stay. **Maintenance** gives the address. What follows applies once that key exists.

Silene contacts nobody without your agreement. In **Maintenance**, **Look for a new version** asks once. **Look every day** asks for you. Nothing is installed until you click **Install**.

Silene then checks that the file really comes from the project, backs up your data, closes, replaces itself and opens again.

**If the new version does not suit you**, the **Go back to version…** button puts the old one back, with the data as they were before the update. What you did since is kept for thirty days in a backup, in the data folder.

With a `.deb`, an `.rpm` or the Microsoft Store, Silene does not replace itself. The first two are updated by installing the new file over the old one; the Store does it alone.

**If the new version does not open at all**: install the old one again from its file, then ask your IT department to put the last backup back (`silene restore`). Silene makes one before each update that it installs itself. For a version you install by hand, it makes one when that version changes the form of the data; otherwise the old one reads them as they are. These backups are erased after thirty days, except the last one.

## Backing up

The **Make a backup** button gives a single `.zip` file, with your catalogue and your answers. The settings of this computer (language, network, updates) are not in it. Keep it somewhere other than this computer. It is not encrypted: store it as an internal document.

## Removing Silene

| | The program | The data |
|---|---|---|
| Windows | Settings, Apps, Silene, **Uninstall** | you are asked while uninstalling |
| Mac | move Silene to the bin | before that, on the page: **Maintenance**, **Erase everything** |
| Linux | the software centre, or deleting the AppImage file | before that, on the page: **Maintenance**, **Erase everything** |

If you keep the data, Silene finds them again the day you reinstall it. Your collection software is never touched.

To run Silene on a Linux server: [Putting a server online](going-online.md).

The section for IT departments (folders, settings, commands, Linux service, container) is in [the French version](../installer.md#pour-un-service-informatique); the [commented settings file](../../packaging/config.example.toml) and `silene --help` are in both languages.
