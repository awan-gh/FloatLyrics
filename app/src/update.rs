//! Updates from GitHub Releases via Velopack (per-user install, no admin).
use crate::{App, Msg};
use velopack::{sources::GithubSource, UpdateCheck, UpdateInfo, UpdateManager};

pub const REPO: &str = "https://github.com/awan-gh/FloatLyrics";

/// Small updates are named "1.0.9.a", which the updater can't parse, so build.ps1 stores them as "1.0.10-a":
/// newer than 1.0.9, older than 1.0.10. This turns the stored form back into the name people see.
pub fn show_version(v: &str) -> String {
    let name = || {
        let (base, letter) = v.split_once('-')?;
        let (major_minor, patch) = base.rsplit_once('.')?;
        Some(format!("{major_minor}.{}.{letter}", patch.parse::<u32>().ok()?.checked_sub(1)?))
    };
    name().unwrap_or_else(|| v.to_string())
}

pub type Pending = Box<UpdateInfo>;

pub enum Event { Status(String), Available { info: Pending, downloaded: bool } }

fn manager() -> Result<UpdateManager, String> {
    UpdateManager::new(GithubSource::new(REPO, None, false), None, None)
        .map_err(|_| "Updates work in the installed app (not this dev build)".to_string())
}

/// `manual` = the user pressed "Check now" (always reports, ignores the Off mode).
pub fn check_in_background(a: &mut App, manual: bool) {
    let mode = a.s.update_mode.clone();
    if mode == "Off" && !manual { return; }
    let tx = a.tx.clone();
    a.update_status = "Checking…".into();
    std::thread::spawn(move || {
        let send = |e| { let _ = tx.send(Msg::Update(e)); };
        let um = match manager() { Ok(m) => m, Err(e) => { send(Event::Status(e)); return; } };
        match um.check_for_updates() {
            Ok(UpdateCheck::UpdateAvailable(info)) => {
                let v = show_version(&info.TargetFullRelease.Version);
                if manual || mode == "Notify" { send(Event::Available { info, downloaded: false }); return; }
                send(Event::Status(format!("Downloading {v}…")));
                match um.download_updates(&info, None) {
                    Ok(()) => {
                        if mode == "Auto" {
                            // exits FloatLyrics and relaunches the new version; only returns on failure
                            if let Err(e) = um.apply_updates_and_restart(&info.TargetFullRelease) {
                                send(Event::Status(format!("Downloaded {v}, but installing failed: {e}. It will install next time FloatLyrics starts.")));
                                return;
                            }
                        }
                        // "Download": stays on disk until the user says install (main() skips it at startup)
                        send(Event::Available { info, downloaded: true });
                    }
                    Err(e) => send(Event::Status(format!("Download failed: {e}"))),
                }
            }
            Ok(_) => send(Event::Status(format!("Up to date ({})", show_version(crate::VERSION)))),
            Err(e) => send(Event::Status(format!("Update check failed: {e}"))),
        }
    });
}

pub fn on_event(a: &mut App, e: Event) {
    match e {
        Event::Status(s) => a.update_status = s,
        Event::Available { info, downloaded } => {
            let v = show_version(&info.TargetFullRelease.Version);
            let state = if downloaded { "downloaded" } else { "available" };
            a.update_status = format!("Version {v} {state} — click the notification or Install now");
            crate::win::balloon(a.hwnd, "FloatLyrics update", &format!("Version {v} is {state}. Click to install."));
            a.pending_update = Some(info);
        }
    }
    push_state(a);
}

pub fn push_state(a: &App) {
    let Some(w) = &a.settings_win else { return };
    w.set_update_status(a.update_status.clone().into());
    w.set_update_ready(a.pending_update.is_some());
}

/// Notification or "Install now" clicked: download if needed and restart into the new version.
pub fn install_now(a: &mut App) {
    let Some(info) = a.pending_update.take() else { return };
    a.s.save();
    a.update_status = "Installing…".into();
    push_state(a);
    let tx = a.tx.clone();
    std::thread::spawn(move || {
        let install = || {
            let um = manager()?;
            um.download_updates(&info, None).map_err(|e| e.to_string())?;
            um.apply_updates_and_restart(&info.TargetFullRelease).map_err(|e| e.to_string())
        };
        if let Err(e) = install() { let _ = tx.send(Msg::Update(Event::Status(format!("Installing failed: {e}")))); }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn small_update_versions() {
        assert_eq!(super::show_version("1.0.10-a"), "1.0.9.a");
        assert_eq!(super::show_version("1.0.9"), "1.0.9");
        // the updater installs whatever compares higher: 1.0.9 < 1.0.9.a < 1.0.9.b < 1.0.10
        let v: Vec<_> = ["1.0.9", "1.0.10-a", "1.0.10-b", "1.0.10"].iter().map(|v| semver::Version::parse(v).unwrap()).collect();
        assert!(v.windows(2).all(|w| w[0] < w[1]));
    }
}
