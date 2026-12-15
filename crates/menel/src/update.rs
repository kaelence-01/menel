//! Updater model: what the version mark, the update chip and its popover show (ADR-0010,
//! ADR-0017 §5).
//!
//! Pure state, no threads and no I/O. The app runs `menel_update::check` and `apply` on
//! background threads and feeds their results here; this module decides what each result means
//! for the chip, the popover and the banner.

use std::time::{Duration, Instant};

use menel_update::{Progress, Release, UpdateError};

use crate::view::vm::{ReleaseInfo, UpdateState, UpdateView};

/// How long the Installed chip stays after the first start of a new version.
pub const INSTALLED_CHIP_FOR: Duration = Duration::from_secs(10);

/// What to do about `last_version` at start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirstStart {
    Nothing,
    Remember,
    Announce,
}

/// Compares the running version with the one in `ui-state.toml`.
pub fn first_start(last: Option<&str>, current: &str) -> FirstStart {
    match last {
        None => FirstStart::Remember,
        Some(l) if l == current => FirstStart::Nothing,
        Some(_) => FirstStart::Announce,
    }
}

pub struct Updater {
    current: String,
    state: UpdateState,
    popover: bool,
    release: Option<Release>,
    /// An `apply` thread is running. Nothing else may start or replace the release meanwhile.
    busy: bool,
    on_close: bool,
    checked_at: Option<Instant>,
    /// The version of the Installed chip and when it goes away.
    just_installed: Option<(String, Instant)>,
}

impl Updater {
    pub fn new(current: &str) -> Self {
        Self {
            current: current.to_owned(),
            state: UpdateState::Idle,
            popover: false,
            release: None,
            busy: false,
            on_close: false,
            checked_at: None,
            just_installed: None,
        }
    }

    pub fn view(&self, now: Instant) -> UpdateView {
        UpdateView {
            current: self.current.clone(),
            state: self.state.clone(),
            popover: self.popover_open(),
            release: self.release.as_ref().map(|r| ReleaseInfo {
                summary: r.summary.clone(),
                size: r.asset.size,
            }),
            on_close: self.on_close_pending(),
            sessions: Vec::new(),
            installed: self
                .just_installed
                .as_ref()
                .filter(|(_, until)| now < *until)
                .map(|(v, _)| v.clone()),
        }
    }

    /// True while an update is downloading or installing. The host connection is expected to
    /// drop then (the host is replaced), so the app must not reconnect to the old one.
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// There is a chip to click: a release, an install under way, a failure or the Installed
    /// chip.
    fn has_chip(&self) -> bool {
        self.state != UpdateState::Idle || self.just_installed.is_some()
    }

    /// The popover is on screen.
    pub fn popover_open(&self) -> bool {
        self.popover && self.has_chip()
    }

    fn can_open(&self) -> bool {
        matches!(
            self.state,
            UpdateState::Available { .. } | UpdateState::Failed { .. }
        )
    }

    /// Whole minutes since a check last answered.
    pub fn checked_minutes(&self, now: Instant) -> Option<u64> {
        self.checked_at
            .map(|t| now.saturating_duration_since(t).as_secs() / 60)
    }

    /// Result of a check. Returns the banner text, if any. Automatic checks are silent on
    /// failure and never touch an update that is already running.
    pub fn checked(
        &mut self,
        result: Result<Option<Release>, UpdateError>,
        manual: bool,
    ) -> Option<String> {
        match result {
            Ok(Some(release)) => {
                if self.busy {
                    return None;
                }
                self.checked_at = Some(Instant::now());
                let version = release.version.to_string();
                if self.release.as_ref().map(|r| r.version) != Some(release.version) {
                    self.on_close = false;
                }
                self.state = UpdateState::Available {
                    version: version.clone(),
                    restarts_host: release.restarts_host(),
                };
                self.release = Some(release);
                manual.then(|| format!("MENEL v{version} is available"))
            }
            Ok(None) => {
                if self.busy {
                    return None;
                }
                self.checked_at = Some(Instant::now());
                if matches!(
                    self.state,
                    UpdateState::Idle | UpdateState::Available { .. }
                ) {
                    self.state = UpdateState::Idle;
                    self.release = None;
                    self.on_close = false;
                }
                manual.then(|| format!("MENEL v{} is up to date", self.current))
            }
            Err(e) => manual.then(|| format!("Could not check for updates: {e}")),
        }
    }

    /// Opens the popover; false when there is nothing to offer.
    pub fn open(&mut self) -> bool {
        self.popover = self.can_open();
        self.popover
    }

    /// A click on the chip.
    pub fn toggle_popover(&mut self) {
        self.popover = !self.popover_open() && self.has_chip();
    }

    pub fn close(&mut self) {
        self.popover = false;
    }

    /// The user chooses (or withdraws) installing when MENEL closes. Only a release that
    /// restarts the host offers it; returns the new choice.
    pub fn toggle_on_close(&mut self) -> bool {
        let offered = matches!(
            self.state,
            UpdateState::Available {
                restarts_host: true,
                ..
            }
        );
        self.on_close = offered && !self.on_close;
        self.on_close
    }

    /// The window is closing and the user asked to install first.
    pub fn on_close_pending(&self) -> bool {
        self.on_close
            && !self.busy
            && matches!(
                self.state,
                UpdateState::Available {
                    restarts_host: true,
                    ..
                }
            )
    }

    /// Begins installing the known release (Update or Retry). Returns it for the worker thread.
    pub fn start(&mut self) -> Option<Release> {
        if self.busy || !self.can_open() {
            return None;
        }
        let release = self.release.clone()?;
        self.state = UpdateState::Downloading {
            version: release.version.to_string(),
            fraction: 0.0,
        };
        self.popover = false;
        self.on_close = false;
        self.busy = true;
        Some(release)
    }

    pub fn progress(&mut self, p: Progress) {
        if !self.busy {
            return;
        }
        let Some(version) = self.release.as_ref().map(|r| r.version.to_string()) else {
            return;
        };
        self.state = match p {
            Progress::Downloading { done, total } => UpdateState::Downloading {
                version,
                fraction: if total == 0 {
                    0.0
                } else {
                    (done as f64 / total as f64).clamp(0.0, 1.0) as f32
                },
            },
            Progress::Verifying
            | Progress::StoppingHost
            | Progress::Installing
            | Progress::InstallingGuest => UpdateState::Installing { version },
        };
    }

    /// The install failed: the chip says so and the popover offers a retry.
    pub fn failed(&mut self, e: &UpdateError) {
        let version = self
            .release
            .as_ref()
            .map(|r| r.version.to_string())
            .unwrap_or_default();
        self.state = UpdateState::Failed {
            version,
            message: e.to_string(),
        };
        self.busy = false;
    }

    /// The install finished but MENEL could not relaunch itself: back to no chip.
    pub fn installed(&mut self) {
        self.state = UpdateState::Idle;
        self.release = None;
        self.popover = false;
        self.busy = false;
    }

    /// Shows the Installed chip for [`INSTALLED_CHIP_FOR`] from `now`.
    pub fn announce(&mut self, version: &str, now: Instant) {
        self.just_installed = Some((version.to_owned(), now + INSTALLED_CHIP_FOR));
    }

    /// When the Installed chip goes away, for the event loop's wake-up.
    pub fn installed_deadline(&self) -> Option<Instant> {
        self.just_installed.as_ref().map(|(_, until)| *until)
    }

    /// Removes the Installed chip once its time is up; true when it just went away.
    pub fn tick(&mut self, now: Instant) -> bool {
        let over = self
            .just_installed
            .as_ref()
            .is_some_and(|(_, until)| now >= *until);
        if over {
            self.just_installed = None;
            if self.state == UpdateState::Idle {
                self.popover = false;
            }
        }
        over
    }

    pub fn notes_url(&self) -> Option<String> {
        self.release.as_ref().map(|r| r.notes_url.clone())
    }
}

#[cfg(test)]
mod tests {
    use menel_update::{Asset, Version};

    use super::*;

    fn release(protocol: u16) -> Release {
        Release {
            version: Version {
                major: 0,
                minor: 2,
                patch: 0,
            },
            tag: "v0.2.0".into(),
            protocol,
            asset: Asset {
                platform: "windows-x86_64".into(),
                name: "menel.zip".into(),
                sha256: "00".into(),
                size: 10,
            },
            archive_url: "https://example.invalid/menel.zip".into(),
            notes_url: "https://example.invalid/notes".into(),
            summary: vec![],
        }
    }

    fn same_protocol() -> Release {
        release(menel_ipc::PROTOCOL_VERSION)
    }

    fn err() -> UpdateError {
        UpdateError::Network("offline".into())
    }

    fn available() -> Updater {
        let mut u = Updater::new("0.1.0");
        u.checked(Ok(Some(same_protocol())), false);
        u
    }

    #[test]
    fn starts_idle_with_the_current_version() {
        let v = Updater::new("0.1.0").view(Instant::now());
        assert_eq!(v.current, "0.1.0");
        assert_eq!(v.state, UpdateState::Idle);
        assert!(!v.popover);
    }

    #[test]
    fn automatic_release_shows_the_chip_without_the_popover() {
        let mut u = Updater::new("0.1.0");
        assert_eq!(u.checked(Ok(Some(same_protocol())), false), None);
        let v = u.view(Instant::now());
        assert_eq!(
            v.state,
            UpdateState::Available {
                version: "0.2.0".into(),
                restarts_host: false
            }
        );
        assert!(!v.popover);
        assert_eq!(
            u.notes_url().as_deref(),
            Some("https://example.invalid/notes")
        );
    }

    #[test]
    fn manual_release_reports_in_the_banner_and_opens_nothing() {
        let mut u = Updater::new("0.1.0");
        let banner = u.checked(Ok(Some(release(menel_ipc::PROTOCOL_VERSION + 1))), true);
        assert_eq!(banner.as_deref(), Some("MENEL v0.2.0 is available"));
        assert!(!u.popover_open());
        assert_eq!(
            u.view(Instant::now()).state,
            UpdateState::Available {
                version: "0.2.0".into(),
                restarts_host: true
            }
        );
    }

    #[test]
    fn up_to_date_banner_only_when_manual() {
        let mut u = Updater::new("0.1.0");
        assert_eq!(u.checked(Ok(None), false), None);
        assert_eq!(
            u.checked(Ok(None), true).as_deref(),
            Some("MENEL v0.1.0 is up to date")
        );
        assert_eq!(u.view(Instant::now()).state, UpdateState::Idle);
    }

    #[test]
    fn no_release_clears_a_stale_available() {
        let mut u = available();
        u.open();
        u.checked(Ok(None), false);
        assert_eq!(u.view(Instant::now()).state, UpdateState::Idle);
        assert!(!u.view(Instant::now()).popover);
        assert!(u.notes_url().is_none());
    }

    #[test]
    fn automatic_error_changes_nothing() {
        let mut u = available();
        let before = u.view(Instant::now());
        assert_eq!(u.checked(Err(err()), false), None);
        assert_eq!(u.view(Instant::now()), before);
    }

    #[test]
    fn manual_error_reports_in_the_banner() {
        let mut u = Updater::new("0.1.0");
        assert_eq!(
            u.checked(Err(err()), true).as_deref(),
            Some("Could not check for updates: cannot reach GitHub: offline")
        );
        assert_eq!(u.view(Instant::now()).state, UpdateState::Idle);
    }

    #[test]
    fn open_and_close_need_something_to_show() {
        let mut u = Updater::new("0.1.0");
        assert!(!u.open());
        let mut u = available();
        assert!(u.open());
        assert!(u.popover_open());
        u.close();
        assert!(!u.popover_open());
    }

    #[test]
    fn start_hands_out_the_release_once() {
        let mut u = available();
        u.open();
        let r = u.start().expect("release");
        assert_eq!(r.tag, "v0.2.0");
        assert!(u.is_busy());
        assert!(!u.popover_open());
        assert_eq!(
            u.view(Instant::now()).state,
            UpdateState::Downloading {
                version: "0.2.0".into(),
                fraction: 0.0
            }
        );
        assert!(u.start().is_none());
    }

    #[test]
    fn start_without_a_release_does_nothing() {
        assert!(Updater::new("0.1.0").start().is_none());
    }

    #[test]
    fn progress_maps_bytes_and_phases() {
        let mut u = available();
        u.start();
        u.progress(Progress::Downloading {
            done: 25,
            total: 100,
        });
        assert_eq!(
            u.view(Instant::now()).state,
            UpdateState::Downloading {
                version: "0.2.0".into(),
                fraction: 0.25
            }
        );
        u.progress(Progress::Downloading { done: 5, total: 0 });
        assert_eq!(
            u.view(Instant::now()).state,
            UpdateState::Downloading {
                version: "0.2.0".into(),
                fraction: 0.0
            }
        );
        for p in [
            Progress::Verifying,
            Progress::StoppingHost,
            Progress::Installing,
            Progress::InstallingGuest,
        ] {
            u.progress(p);
            assert_eq!(
                u.view(Instant::now()).state,
                UpdateState::Installing {
                    version: "0.2.0".into()
                }
            );
        }
    }

    #[test]
    fn a_late_progress_does_not_revive_a_failed_update() {
        let mut u = available();
        u.start();
        u.failed(&err());
        u.progress(Progress::Installing);
        assert!(matches!(
            u.view(Instant::now()).state,
            UpdateState::Failed { .. }
        ));
    }

    #[test]
    fn checks_do_not_disturb_a_running_update() {
        let mut u = available();
        u.start();
        u.progress(Progress::Downloading { done: 1, total: 2 });
        let before = u.view(Instant::now());
        u.checked(Ok(None), false);
        u.checked(Ok(None), true);
        u.checked(Ok(Some(same_protocol())), true);
        u.checked(Err(err()), true);
        assert_eq!(u.view(Instant::now()), before);
        assert!(u.is_busy());
        assert!(u.start().is_none());
    }

    #[test]
    fn failure_shows_the_chip_without_opening_and_allows_a_retry() {
        let mut u = available();
        u.start();
        u.failed(&err());
        assert!(!u.is_busy());
        assert!(!u.popover_open());
        assert!(u.open());
        assert_eq!(
            u.view(Instant::now()).state,
            UpdateState::Failed {
                version: "0.2.0".into(),
                message: "cannot reach GitHub: offline".into()
            }
        );
        u.checked(Ok(None), false);
        assert!(matches!(
            u.view(Instant::now()).state,
            UpdateState::Failed { .. }
        ));
        assert!(u.start().is_some());
    }

    #[test]
    fn installed_goes_back_to_idle() {
        let mut u = available();
        u.start();
        u.installed();
        assert_eq!(u.view(Instant::now()).state, UpdateState::Idle);
        assert!(!u.is_busy());
    }

    #[test]
    fn toggling_the_chip_opens_and_closes_the_popover() {
        let mut u = Updater::new("0.1.0");
        u.toggle_popover();
        assert!(!u.popover_open());
        let mut u = available();
        u.toggle_popover();
        assert!(u.popover_open());
        u.toggle_popover();
        assert!(!u.popover_open());
    }

    #[test]
    fn a_running_update_keeps_a_chip_with_a_popover() {
        let mut u = available();
        u.start();
        u.toggle_popover();
        assert!(u.popover_open());
    }

    #[test]
    fn on_close_is_only_offered_when_the_host_restarts() {
        let mut keeps = available();
        assert!(!keeps.toggle_on_close());
        assert!(!keeps.on_close_pending());
        let mut u = Updater::new("0.1.0");
        u.checked(Ok(Some(release(menel_ipc::PROTOCOL_VERSION + 1))), false);
        assert!(u.toggle_on_close());
        assert!(u.on_close_pending());
        assert!(u.view(Instant::now()).on_close);
        assert!(!u.toggle_on_close());
        assert!(!u.on_close_pending());
    }

    #[test]
    fn starting_clears_the_on_close_choice() {
        let mut u = Updater::new("0.1.0");
        u.checked(Ok(Some(release(menel_ipc::PROTOCOL_VERSION + 1))), false);
        u.toggle_on_close();
        u.start();
        assert!(!u.on_close_pending());
        u.failed(&err());
        assert!(!u.on_close_pending());
    }

    #[test]
    fn the_last_check_is_tracked_in_minutes() {
        let mut u = Updater::new("0.1.0");
        let now = Instant::now();
        assert_eq!(u.checked_minutes(now), None);
        u.checked(Ok(None), false);
        assert_eq!(u.checked_minutes(Instant::now()), Some(0));
        assert_eq!(
            u.checked_minutes(Instant::now() + Duration::from_secs(185)),
            Some(3)
        );
        let mut failing = Updater::new("0.1.0");
        failing.checked(Err(err()), true);
        assert_eq!(failing.checked_minutes(now), None);
    }

    #[test]
    fn first_start_tells_new_versions_from_the_rest() {
        assert_eq!(first_start(None, "0.2.3"), FirstStart::Remember);
        assert_eq!(first_start(Some("0.2.3"), "0.2.3"), FirstStart::Nothing);
        assert_eq!(first_start(Some("0.2.2"), "0.2.3"), FirstStart::Announce);
    }

    #[test]
    fn the_installed_chip_lasts_ten_seconds() {
        let mut u = Updater::new("0.2.3");
        let t0 = Instant::now();
        assert_eq!(u.installed_deadline(), None);
        u.announce("0.2.3", t0);
        assert_eq!(u.view(t0).installed.as_deref(), Some("0.2.3"));
        assert_eq!(u.installed_deadline(), Some(t0 + INSTALLED_CHIP_FOR));
        let before = t0 + Duration::from_secs(9);
        assert!(!u.tick(before));
        assert_eq!(u.view(before).installed.as_deref(), Some("0.2.3"));
        let after = t0 + Duration::from_secs(10);
        assert_eq!(u.view(after).installed, None);
        assert!(u.tick(after));
        assert!(!u.tick(after));
        assert_eq!(u.installed_deadline(), None);
    }

    #[test]
    fn the_installed_chip_can_open_its_popover_and_closes_with_it() {
        let mut u = Updater::new("0.2.3");
        let t0 = Instant::now();
        u.announce("0.2.3", t0);
        u.toggle_popover();
        assert!(u.popover_open());
        u.tick(t0 + INSTALLED_CHIP_FOR);
        assert!(!u.popover_open());
    }
}
