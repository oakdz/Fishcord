// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! macOS integration: app bundles, launchd agents (the service and the menu bar app at login), and
//! opening files. Windows and Linux have their own versions in `service` and `desktop`.

use crate::config::Paths;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SERVICE: &str = "io.github.oakdz.fishcord.proxy";
const MENU_BAR: &str = "io.github.oakdz.fishcord.menubar";

// ---- app bundles -----------------------------------------------------------------------------------

/// The program inside `Some.app`, or None if `path` isn't an app bundle.
pub fn bundle_executable(path: &Path) -> Option<PathBuf> {
    if path.extension()? != "app" || !path.is_dir() {
        return None;
    }
    let programs = path.join("Contents/MacOS");
    let named = Command::new("/usr/bin/plutil")
        .args(["-extract", "CFBundleExecutable", "raw", "-o", "-"])
        .arg(path.join("Contents/Info.plist"))
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| programs.join(String::from_utf8_lossy(&o.stdout).trim()));
    named
        .into_iter()
        .chain(path.file_stem().map(|s| programs.join(s)))
        .find(|p| p.is_file())
}

/// The first of these apps found in /Applications or ~/Applications.
pub fn find_app(names: &[&str]) -> Option<PathBuf> {
    let mut roots = vec![PathBuf::from("/Applications")];
    roots.extend(dirs::home_dir().map(|h| h.join("Applications")));
    names
        .iter()
        .flat_map(|n| roots.iter().map(move |r| r.join(format!("{n}.app"))))
        .find_map(|p| bundle_executable(&p))
}

/// A Phoenix build kept in an Applications folder. (Versioned installs under
/// `~/Library/Application Support/discord` are found by `launch`.)
pub fn find_phoenix_app() -> Option<PathBuf> {
    find_app(&[
        "Discord Phoenix",
        "DiscordDevelopment",
        "Discord Development",
    ])
}

// macOS treats every process of an app bundle as "the app is open". If the menu bar icon ran from
// Fishcord.app itself, double-clicking Fishcord.app would only poke the icon and never open the
// window, so the bundle carries a helper app for the menu bar (see scripts/build-macos.sh).
const HELPER: &str = "Contents/Library/LoginItems/Fishcord Menu Bar.app";

/// The outermost `.app` that `exe` is part of.
fn outer_app(exe: &Path) -> Option<&Path> {
    exe.ancestors()
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .last()
}

fn helper_exe(exe: &Path) -> Option<PathBuf> {
    let helper = outer_app(exe)?.join(HELPER).join("Contents/MacOS/fishcord");
    helper.is_file().then_some(helper)
}

/// Whether this process is the menu bar helper app.
pub fn is_menu_bar_helper() -> bool {
    std::env::current_exe().is_ok_and(|exe| exe.to_string_lossy().contains(HELPER))
}

/// How to start `gui` or `tray` from inside Fishcord.app. None for a plain binary.
pub fn bundled(subcommand: &str) -> Option<Command> {
    let exe = std::env::current_exe().ok()?;
    match subcommand {
        "tray" => {
            let mut cmd = Command::new(helper_exe(&exe)?);
            cmd.arg("tray");
            Some(cmd)
        }
        "gui" => {
            let mut cmd = Command::new("/usr/bin/open");
            cmd.arg(outer_app(&exe)?);
            Some(cmd)
        }
        _ => None,
    }
}

/// Start an app through LaunchServices instead of running its program directly.
///
/// macOS holds the program that started another one responsible for what it does: Discord would ask
/// for the microphone in Fishcord's name, and be killed for it, because Fishcord has no use for one.
/// Commands that aren't an app's main program stay as they are.
pub fn through_launch_services(cmd: Command) -> Command {
    let Some(app) = Path::new(cmd.get_program())
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf)
    else {
        return cmd;
    };
    // Without arguments `open` prints its options. Old versions can't pass the proxy settings on.
    let options = Command::new("/usr/bin/open").output();
    if !options.is_ok_and(|o| String::from_utf8_lossy(&o.stderr).contains("--env")) {
        return cmd;
    }
    open_command(&app, &cmd)
}

fn open_command(app: &Path, cmd: &Command) -> Command {
    let mut open = Command::new("/usr/bin/open");
    // New instance, and stay until it quits so we can tell when Discord is gone.
    open.args(["-n", "-W", "-a"]).arg(app);
    for (key, value) in cmd.get_envs() {
        if let Some(value) = value {
            let mut pair = key.to_os_string();
            pair.push("=");
            pair.push(value);
            open.arg("--env").arg(pair);
        }
    }
    open.arg("--args").args(cmd.get_args());
    open
}

/// Open a file or folder with its default app.
pub fn open(path: &Path) {
    match Command::new("/usr/bin/open").arg(path).spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => tracing::warn!("open {}: {e}", path.display()),
    }
}

// ---- launchd ---------------------------------------------------------------------------------------

fn agent_path(label: &str) -> PathBuf {
    dirs::home_dir()
        .unwrap_or_default()
        .join("Library/LaunchAgents")
        .join(format!("{label}.plist"))
}

/// Where launchd should find us later. An app opened straight from the download folder runs from a
/// random read-only copy ("translocation") that is gone after a restart.
fn stable_exe() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("finding the fishcord binary")?;
    if exe.to_string_lossy().contains("/AppTranslocation/") {
        bail!("move Fishcord to your Applications folder and open it from there first");
    }
    Ok(exe)
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

struct Agent<'a> {
    label: &'a str,
    exe: &'a Path,
    subcommand: &'a str,
    at_login: bool,
    restart: bool,
    log: &'a Path,
}

fn agent_plist(a: &Agent, env: &[(String, String)]) -> String {
    let mut body = format!(
        "\t<key>Label</key>\n\t<string>{}</string>\n\
         \t<key>ProgramArguments</key>\n\t<array>\n\t\t<string>{}</string>\n\t\t<string>{}</string>\n\t</array>\n\
         \t<key>RunAtLoad</key>\n\t<{}/>\n\
         \t<key>StandardErrorPath</key>\n\t<string>{}</string>\n\
         \t<key>StandardOutPath</key>\n\t<string>{}</string>\n",
        xml(a.label),
        xml(&a.exe.to_string_lossy()),
        xml(a.subcommand),
        a.at_login,
        xml(&a.log.to_string_lossy()),
        xml(&a.log.to_string_lossy()),
    );
    // SuccessfulExit makes launchd start the job at load whatever RunAtLoad says, so it only goes
    // in when it should start at login anyway.
    if a.restart && a.at_login {
        body.push_str(
            "\t<key>KeepAlive</key>\n\t<dict>\n\t\t<key>SuccessfulExit</key>\n\t\t<false/>\n\t</dict>\n",
        );
    }
    if !env.is_empty() {
        body.push_str("\t<key>EnvironmentVariables</key>\n\t<dict>\n");
        for (k, v) in env {
            body.push_str(&format!(
                "\t\t<key>{}</key>\n\t\t<string>{}</string>\n",
                xml(k),
                xml(v)
            ));
        }
        body.push_str("\t</dict>\n");
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n{body}</dict>\n</plist>\n"
    )
}

fn write_agent(label: &str, subcommand: &str, at_login: bool, restart: bool) -> Result<()> {
    let paths = Paths::resolve();
    let logs = paths.data.join("logs");
    std::fs::create_dir_all(&logs)?;
    let env: Vec<_> = ["FISHCORD_CONFIG", "FISHCORD_DATA", "FISHCORD_LOG"]
        .iter()
        .filter_map(|k| Some((k.to_string(), std::env::var(k).ok()?)))
        .collect();
    let mut exe = stable_exe()?;
    if label == MENU_BAR
        && let Some(helper) = helper_exe(&exe)
    {
        exe = helper;
    }
    let text = agent_plist(
        &Agent {
            label,
            exe: &exe,
            subcommand,
            at_login,
            restart,
            log: &logs.join("service.log"),
        },
        &env,
    );
    let path = agent_path(label);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
}

fn remove_agent(label: &str) -> Result<()> {
    match std::fs::remove_file(agent_path(label)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// `gui/<uid>`, the launchd domain of the logged-in user.
fn domain() -> Result<String> {
    let out = Command::new("/usr/bin/id").arg("-u").output()?;
    Ok(format!(
        "gui/{}",
        String::from_utf8_lossy(&out.stdout).trim()
    ))
}

fn launchctl(args: &[&str]) -> Result<Output> {
    Command::new("/bin/launchctl")
        .args(args)
        .output()
        .context("running launchctl")
}

fn launchctl_ok(args: &[&str]) -> Result<()> {
    let out = launchctl(args)?;
    if !out.status.success() {
        bail!(
            "launchctl {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

fn service_target() -> Result<String> {
    Ok(format!("{}/{SERVICE}", domain()?))
}

fn loaded() -> bool {
    service_target()
        .and_then(|t| launchctl(&["print", &t]))
        .is_ok_and(|o| o.status.success())
}

pub fn service_installed() -> bool {
    agent_path(SERVICE).is_file()
}

pub fn service_active() -> bool {
    service_target()
        .and_then(|t| launchctl(&["print", &t]))
        .is_ok_and(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .any(|l| l.trim() == "state = running")
        })
}

pub fn service_start() -> Result<()> {
    if !service_installed() {
        bail!("not installed (install it with `fishcord service install --auto-start`)");
    }
    if !loaded() {
        let plist = agent_path(SERVICE);
        launchctl_ok(&["bootstrap", &domain()?, &plist.to_string_lossy()])?;
    }
    launchctl_ok(&["kickstart", &service_target()?])
}

/// Unload it: a plain kill would count as a crash and launchd would start it again.
pub fn service_stop() -> Result<()> {
    if !loaded() {
        return Ok(());
    }
    launchctl_ok(&["bootout", &service_target()?])?;
    // bootout can return before the job is gone, and loading it again would then fail.
    for _ in 0..40 {
        if !loaded() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(())
}

pub fn service_install(paths: &Paths, auto_start: bool, menu_bar: bool) -> Result<()> {
    service_stop()?;
    write_agent(SERVICE, "run", auto_start, true)?;
    service_start()?;
    println!("installed and started {}", agent_path(SERVICE).display());
    if auto_start {
        println!("starts at login");
    }
    if menu_bar {
        set_autostart(true)?;
        println!("menu bar app starts at login");
    }
    println!("logs: {}", paths.data.join("logs/service.log").display());
    Ok(())
}

pub fn service_uninstall() -> Result<()> {
    if !service_installed() {
        println!("not installed");
        return Ok(());
    }
    service_stop()?;
    remove_agent(SERVICE)?;
    println!("stopped and removed {}", agent_path(SERVICE).display());
    Ok(())
}

pub fn service_status() -> Result<()> {
    println!(
        "{}",
        if !service_installed() {
            "not installed (install it with `fishcord service install --auto-start`)"
        } else if service_active() {
            "running"
        } else {
            "installed, stopped"
        }
    );
    Ok(())
}

/// Whether the menu bar app starts at login.
pub fn autostart_enabled() -> bool {
    agent_path(MENU_BAR).is_file()
}

/// Takes effect at the next login; launchd reads the folder then.
pub fn set_autostart(on: bool) -> Result<()> {
    if on {
        write_agent(MENU_BAR, "tray", true, false)
    } else {
        remove_agent(MENU_BAR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_is_valid_and_escaped() {
        let text = agent_plist(
            &Agent {
                label: SERVICE,
                exe: Path::new("/Applications/Fish & <Chips>.app/Contents/MacOS/fishcord"),
                subcommand: "run",
                at_login: true,
                restart: true,
                log: Path::new("/tmp/fishcord.log"),
            },
            &[("FISHCORD_LOG".into(), "fishcord=debug".into())],
        );
        let file = std::env::temp_dir().join(format!("fishcord-{}.plist", std::process::id()));
        std::fs::write(&file, &text).unwrap();
        let lint = Command::new("/usr/bin/plutil")
            .arg("-lint")
            .arg(&file)
            .output()
            .unwrap();
        assert!(lint.status.success(), "{lint:?}\n{text}");
        let exe = Command::new("/usr/bin/plutil")
            .args(["-extract", "ProgramArguments.0", "raw", "-o", "-"])
            .arg(&file)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&exe.stdout).trim(),
            "/Applications/Fish & <Chips>.app/Contents/MacOS/fishcord"
        );
        std::fs::remove_file(&file).ok();
    }

    #[test]
    fn apps_start_through_launch_services_with_everything_they_need() {
        let mut cmd = Command::new("/Applications/Discord.app/Contents/MacOS/Discord");
        cmd.arg("--proxy-server=http://x")
            .env("HTTPS_PROXY", "http://x");
        let open = open_command(Path::new("/Applications/Discord.app"), &cmd);
        let args: Vec<_> = open.get_args().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(
            args,
            [
                "-n",
                "-W",
                "-a",
                "/Applications/Discord.app",
                "--env",
                "HTTPS_PROXY=http://x",
                "--args",
                "--proxy-server=http://x"
            ]
        );
        // This machine is new enough to do it, and plain programs are left alone.
        assert_eq!(through_launch_services(cmd).get_program(), "/usr/bin/open");
        let plain = through_launch_services(Command::new("/usr/bin/true"));
        assert_eq!(plain.get_program(), "/usr/bin/true");
    }

    #[test]
    fn helper_and_window_share_the_outer_app() {
        let main = Path::new("/Applications/Fishcord.app/Contents/MacOS/fishcord");
        let helper = Path::new("/Applications/Fishcord.app")
            .join(HELPER)
            .join("Contents/MacOS/fishcord");
        let app = Some(Path::new("/Applications/Fishcord.app"));
        assert_eq!(outer_app(main), app);
        assert_eq!(outer_app(&helper), app);
        assert_eq!(outer_app(Path::new("/usr/local/bin/fishcord")), None);
    }

    #[test]
    fn finds_the_program_inside_an_app() {
        let app = std::env::temp_dir().join(format!("Fishcord Test {}.app", std::process::id()));
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(app.join("Contents/MacOS/RealName"), "x").unwrap();
        std::fs::write(
            app.join("Contents/Info.plist"),
            "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>RealName</string></dict></plist>",
        )
        .unwrap();
        assert!(bundle_executable(&app).unwrap().ends_with("RealName"));
        assert!(bundle_executable(Path::new("/usr/bin/true")).is_none());
        std::fs::remove_dir_all(&app).ok();
    }
}
