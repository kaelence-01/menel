//! Updater model: what the version mark and the update dialog show (ADR-0010).
//!
//! Pure state, no threads and no I/O. The app runs `menel_update::check` and `apply` on
//! background threads and feeds their results here; this module decides what each result means
//! for the mark, the dialog and the banner.

use menel_update::{Progress, Release, UpdateError};

use crate::view::vm::{UpdateState, UpdateView};

pub struct Updater {
    current: String,
    state: UpdateState,
    dialog: bool,
    release: Option<Release>,
    /// An `apply` thread is running. Nothing else may start or replace the release meanwhile.
    busy: bool,
}

impl Updater {
    pub fn new(current: &str) -> Self {
        Self {
            current: current.to_owned(),
            state: UpdateState::Idle,
            dialog: false,
            release: None,
            busy: false,
        }
    }

    pub fn view(&self) -> UpdateView {
        UpdateView {
            current: self.current.clone(),
            state: self.state.clone(),
            dialog: self.dialog,
        }
    }

    /// True while an update is downloading or installing. The host connection is expected to
    /// drop then (the host is replaced), so the app must not reconnect to the old one.
    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// The dialog is on screen: it only exists for `Available` and `Failed`.
    pub fn dialog_open(&self) -> bool {
        self.dialog && self.can_open()
    }

    fn can_open(&self) -> bool {
        matches!(
            self.state,
            UpdateState::Available { .. } | UpdateState::Failed { .. }
        )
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
                self.state = UpdateState::Available {
                    version: release.version.to_string(),
                    restarts_host: release.restarts_host(),
                };
                self.release = Some(release);
                if manual {
                    self.dialog = true;
                }
                None
            }
            Ok(None) => {
                if matches!(
                    self.state,
                    UpdateState::Idle | UpdateState::Available { .. }
                ) {
                    self.state = UpdateState::Idle;
                    self.release = None;
                    self.dialog = false;
                }
                manual.then(|| format!("MENEL v{} is up to date", self.current))
            }
            Err(e) => manual.then(|| format!("Could not check for updates: {e}")),
        }
    }

    /// Opens the dialog; false when there is nothing to show.
    pub fn open(&mut self) -> bool {
        self.dialog = self.can_open();
        self.dialog
    }

    pub fn close(&mut self) {
        self.dialog = false;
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
        self.dialog = false;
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

    /// The install failed: show why and let the user retry.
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
        self.dialog = true;
    }

    /// The install finished but MENEL could not relaunch itself: back to the plain mark.
    pub fn installed(&mut self) {
        self.state = UpdateState::Idle;
        self.release = None;
        self.dialog = false;
        self.busy = false;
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
        let v = Updater::new("0.1.0").view();
        assert_eq!(v.current, "0.1.0");
        assert_eq!(v.state, UpdateState::Idle);
        assert!(!v.dialog);
    }

    #[test]
    fn automatic_release_shows_the_mark_without_the_dialog() {
        let mut u = Updater::new("0.1.0");
        assert_eq!(u.checked(Ok(Some(same_protocol())), false), None);
        let v = u.view();
        assert_eq!(
            v.state,
            UpdateState::Available {
                version: "0.2.0".into(),
                restarts_host: false
            }
        );
        assert!(!v.dialog);
        assert_eq!(
            u.notes_url().as_deref(),
            Some("https://example.invalid/notes")
        );
    }

    #[test]
    fn manual_release_opens_the_dialog() {
        let mut u = Updater::new("0.1.0");
        u.checked(Ok(Some(release(menel_ipc::PROTOCOL_VERSION + 1))), true);
        assert!(u.dialog_open());
        assert_eq!(
            u.view().state,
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
        assert_eq!(u.view().state, UpdateState::Idle);
    }

    #[test]
    fn no_release_clears_a_stale_available() {
        let mut u = available();
        u.open();
        u.checked(Ok(None), false);
        assert_eq!(u.view().state, UpdateState::Idle);
        assert!(!u.view().dialog);
        assert!(u.notes_url().is_none());
    }

    #[test]
    fn automatic_error_changes_nothing() {
        let mut u = available();
        let before = u.view();
        assert_eq!(u.checked(Err(err()), false), None);
        assert_eq!(u.view(), before);
    }

    #[test]
    fn manual_error_reports_in_the_banner() {
        let mut u = Updater::new("0.1.0");
        assert_eq!(
            u.checked(Err(err()), true).as_deref(),
            Some("Could not check for updates: cannot reach GitHub: offline")
        );
        assert_eq!(u.view().state, UpdateState::Idle);
    }

    #[test]
    fn open_and_close_need_something_to_show() {
        let mut u = Updater::new("0.1.0");
        assert!(!u.open());
        let mut u = available();
        assert!(u.open());
        assert!(u.dialog_open());
        u.close();
        assert!(!u.dialog_open());
    }

    #[test]
    fn start_hands_out_the_release_once() {
        let mut u = available();
        u.open();
        let r = u.start().expect("release");
        assert_eq!(r.tag, "v0.2.0");
        assert!(u.is_busy());
        assert!(!u.dialog_open());
        assert_eq!(
            u.view().state,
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
            u.view().state,
            UpdateState::Downloading {
                version: "0.2.0".into(),
                fraction: 0.25
            }
        );
        u.progress(Progress::Downloading { done: 5, total: 0 });
        assert_eq!(
            u.view().state,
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
                u.view().state,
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
        assert!(matches!(u.view().state, UpdateState::Failed { .. }));
    }

    #[test]
    fn checks_do_not_disturb_a_running_update() {
        let mut u = available();
        u.start();
        u.progress(Progress::Downloading { done: 1, total: 2 });
        let before = u.view();
        u.checked(Ok(None), false);
        u.checked(Ok(None), true);
        u.checked(Ok(Some(same_protocol())), true);
        u.checked(Err(err()), true);
        assert_eq!(u.view(), before);
        assert!(u.is_busy());
        assert!(u.start().is_none());
    }

    #[test]
    fn failure_opens_the_dialog_and_allows_a_retry() {
        let mut u = available();
        u.start();
        u.failed(&err());
        assert!(!u.is_busy());
        assert!(u.dialog_open());
        assert_eq!(
            u.view().state,
            UpdateState::Failed {
                version: "0.2.0".into(),
                message: "cannot reach GitHub: offline".into()
            }
        );
        u.checked(Ok(None), false);
        assert!(matches!(u.view().state, UpdateState::Failed { .. }));
        assert!(u.start().is_some());
    }

    #[test]
    fn installed_goes_back_to_idle() {
        let mut u = available();
        u.start();
        u.installed();
        assert_eq!(u.view().state, UpdateState::Idle);
        assert!(!u.is_busy());
    }
}
