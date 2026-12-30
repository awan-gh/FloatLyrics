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

pub enum Event { Status(String), Available(Pending), Downloaded(Pending) }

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
                if manual || mode == "Notify" { send(Event::Available(info)); return; }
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
                        // "Download": installed when FloatLyrics exits (see install_on_exit) or at the next start
                        send(Event::Downloaded(info));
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
        Event::Available(info) => {
            let v = show_version(&info.TargetFullRelease.Version);
            a.update_status = format!("Version {v} available — click the notification or Check again to install");
            crate::win::balloon(a.hwnd, "FloatLyrics update", &format!("Version {v} is available. Click to install."));
            a.pending_update = Some(info);
        }
        Event::Downloaded(info) => {
            a.update_downloaded = true;
            let v = show_version(&info.TargetFullRelease.Version);
            a.update_status = format!("Version {v} downloaded — installs when FloatLyrics exits");
            crate::win::balloon(a.hwnd, "FloatLyrics update", &format!("Version {v} will be installed when you exit."));
        }
    }
    if let Some(w) = &a.settings_win { w.set_update_status(a.update_status.clone().into()); }
}

/// At startup: an update that was downloaded earlier but never installed (e.g. the PC was shut down)
/// is installed now. Exits and relaunches into the new version when there is one.
pub fn install_pending_at_startup() {
    let Ok(um) = manager() else { return };
    if let Some(asset) = um.get_update_pending_restart() {
        let _ = um.apply_updates_and_restart(&asset);
    }
}

/// On exit: hand a downloaded update to the installer now — it only waits ~60 s for the app to close,
/// so it must start right before we exit, not when the download finished.
pub fn install_on_exit(a: &App) {
    if !a.update_downloaded { return; }
    if let Ok(um) = manager() {
        if let Some(asset) = um.get_update_pending_restart() {
            let _ = um.wait_exit_then_apply_updates(&asset, true, false, Vec::<String>::new());
        }
    }
}

/// Notification clicked: download and restart into the new version.
pub fn install_now(a: &mut App) {
    let Some(info) = a.pending_update.take() else { return };
    a.s.save();
    a.update_status = "Installing…".into();
    std::thread::spawn(move || {
        if let Ok(um) = manager() {
            if um.download_updates(&info, None).is_ok() { let _ = um.apply_updates_and_restart(&info.TargetFullRelease); }
        }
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
