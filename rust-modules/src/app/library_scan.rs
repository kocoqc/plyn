//! The top strip's scan mark (owner, 2026-12-20): ask the household server(s)
//! to scan every library, then reload Home's lists.
//!
//! The press arrives as the typed effect `LoopReq::ScanLibraries`; the loop
//! hands it to [`LibraryScan::start`] on the frame thread, which captures the
//! household clients (never a friend's share — scanning is the server owner's
//! verb, and PMS refuses it for anyone else) and starts ONE worker. The worker
//! reads each server's `/library/sections` and sends
//! `GET /library/sections/{id}/refresh` for every section, so music/photo
//! libraries the browse directory never lists are scanned too. Its outcome
//! returns on a channel the frame loop polls ([`LibraryScan::poll`]); a landed
//! outcome owes a Home refetch at once and one more [`RESCAN_REFETCH_MS`]
//! later, because PMS scans asynchronously — the first refetch may predate the
//! new items, and the notification feed covers whatever lands after the second.
//!
//! Feedback is an IN-APP notice pill drawn by the frame loop, in the owner's
//! words. The television's own toast was tried first and never showed on the
//! owner's set (2026-12-21: pressed scan, no "Đang quét" / "Đã quét xong") —
//! a jailed debug app's createToast is refused or swallowed, so the app draws
//! its own. (No Vietnamese locale ships; `Mới thêm` set the precedent.)

use std::sync::mpsc::{Receiver, TryRecvError};

/// How long after the scan commands land the second Home refetch is owed.
const RESCAN_REFETCH_MS: u32 = 20_000;

const SCANNING: &str = "Đang quét thư viện…";

/// What one scan run did, by section.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Outcome {
    /// Sections whose refresh PMS accepted (2xx): the scan is queued server-side.
    accepted: usize,
    /// Sections PMS refused with 401/403: this profile is not the server admin.
    refused: usize,
    /// Sections (or whole servers) that never answered.
    failed: usize,
}

/// The toast an outcome earns. "Đã quét xong" is the owner's wording for the
/// commands landing; the scan itself continues on the server.
fn outcome_message(outcome: Outcome) -> &'static str {
    if outcome.accepted > 0 && outcome.refused == 0 && outcome.failed == 0 {
        "Đã quét xong"
    } else if outcome.accepted > 0 {
        "Đã quét một phần thư viện"
    } else if outcome.refused > 0 {
        "Không có quyền quét thư viện (cần tài khoản chủ server)"
    } else {
        "Quét thư viện thất bại"
    }
}

/// How long the outcome notice stays up.
const NOTICE_MS: u32 = 5_000;

/// The household servers' clients, captured at the press: owned or Plex Home
/// servers only. With none described (a dev/mock boot describes nobody), the
/// current server stands in — it is the primary the strip is browsing.
fn household_clients() -> Vec<&'static plx_plex::plex::Client> {
    let clients: Vec<_> = plx_plex::plex::server_ids()
        .filter(|sid| plx_plex::plex::server_facts(*sid).is_some_and(|f| f.owned || f.home))
        .filter_map(plx_plex::plex::client_for)
        .collect();
    if clients.is_empty() {
        plx_plex::plex::client_opt().into_iter().collect()
    } else {
        clients
    }
}

/// Scan every library of every client in `clients`. Worker-thread only.
fn scan(clients: &[&'static plx_plex::plex::Client]) -> Outcome {
    let mut outcome = Outcome::default();
    for client in clients {
        let Some(sections) = client.sections() else {
            outcome.failed += 1;
            continue;
        };
        for section in &sections.directory {
            let Ok(key) = section.key.parse::<i64>() else { continue };
            match client.refresh_section(key) {
                Some(200..=299) => outcome.accepted += 1,
                Some(401 | 403) => outcome.refused += 1,
                _ => outcome.failed += 1,
            }
        }
    }
    outcome
}

/// The scan's frame-thread state, owned by the bridge's retained half.
#[derive(Default)]
pub(crate) struct LibraryScan {
    /// The in-flight worker's answer channel; `Some` is also the
    /// one-scan-at-a-time latch.
    pending: Option<Receiver<Outcome>>,
    /// When the second Home refetch is owed (frame clock, ms).
    refetch_at: Option<u32>,
    /// The in-app notice: text + expiry (frame clock, ms). While a scan runs
    /// it reads SCANNING and `poll` keeps pushing the expiry out.
    notice: Option<(&'static str, u32)>,
    /// The notice text the loop was last told to present. A settled screen
    /// presents nothing on its own, so a change (scanning -> outcome, outcome
    /// -> expired) must be reported for the loop to buy a frame with damage;
    /// without it the outcome pill would wait for the next keypress.
    notice_presented: Option<&'static str>,
}

/// One frame's poll answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScanPoll {
    /// Home's lists are owed a refetch now.
    pub(crate) refetch_owed: bool,
    /// The notice to draw changed since the last poll: present a frame.
    pub(crate) notice_changed: bool,
}

impl LibraryScan {
    /// The press: start a scan, or say the one already running is still going.
    pub(crate) fn start(&mut self, now: u32) {
        if self.pending.is_some() {
            self.show(SCANNING, now);
            return;
        }
        let clients = household_clients();
        if clients.is_empty() {
            self.show(outcome_message(Outcome::default()), now);
            return;
        }
        self.show(SCANNING, now);
        let (tx, rx) = std::sync::mpsc::channel();
        let started = plx_base::task::spawn_small("library scan", move || {
            let outcome = scan(&clients);
            plx_base::eventlog::log(&format!(
                "library scan: accepted={} refused={} failed={}",
                outcome.accepted, outcome.refused, outcome.failed
            ));
            let _ = tx.send(outcome);
        });
        if started {
            self.pending = Some(rx);
        } else {
            self.show(outcome_message(Outcome::default()), now);
        }
    }

    /// One frame's look. `now` MUST be the real frame clock: the loop polls
    /// in its pump phase, before `Frame::now` is stamped in results, so a
    /// caller passing that field passes 0 — every expiry then lands at
    /// NOTICE_MS after boot and the draw (real clock) reads the notice as
    /// long expired. That was the 0.1s flash on the owner's set
    /// (2026-12-21): "Đang quét" showed for the press frame only and
    /// "Đã quét xong" never appeared.
    pub(crate) fn poll(&mut self, now: u32) -> ScanPoll {
        let mut owed = false;
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(outcome) => {
                    self.pending = None;
                    self.show(outcome_message(outcome), now);
                    self.refetch_at = Some(now.wrapping_add(RESCAN_REFETCH_MS));
                    owed = true;
                }
                Err(TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.show(outcome_message(Outcome::default()), now);
                }
                Err(TryRecvError::Empty) => self.show(SCANNING, now),
            }
        }
        if self.refetch_at.is_some_and(|at| now.wrapping_sub(at) < u32::MAX / 2) {
            self.refetch_at = None;
            owed = true;
        }
        let current = self.notice(now);
        let notice_changed = current != self.notice_presented;
        if notice_changed {
            self.notice_presented = current;
        }
        ScanPoll { refetch_owed: owed, notice_changed }
    }

    fn show(&mut self, message: &'static str, now: u32) {
        self.notice = Some((message, now.wrapping_add(NOTICE_MS)));
    }

    /// The notice to draw this frame, if any.
    pub(crate) fn notice(&self, now: u32) -> Option<&'static str> {
        self.notice.filter(|(_, until)| now.wrapping_sub(*until) >= u32::MAX / 2).map(|(m, _)| m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outcome_wording_names_what_happened() {
        let outcome = |accepted, refused, failed| Outcome { accepted, refused, failed };
        assert_eq!(outcome_message(outcome(3, 0, 0)), "Đã quét xong");
        assert_eq!(outcome_message(outcome(2, 1, 0)), "Đã quét một phần thư viện");
        assert_eq!(outcome_message(outcome(2, 0, 1)), "Đã quét một phần thư viện");
        assert_eq!(outcome_message(outcome(0, 3, 0)),
            "Không có quyền quét thư viện (cần tài khoản chủ server)");
        assert_eq!(outcome_message(outcome(0, 0, 1)), "Quét thư viện thất bại");
        assert_eq!(outcome_message(outcome(0, 0, 0)), "Quét thư viện thất bại");
    }

    #[test]
    fn the_notice_shows_while_scanning_and_expires_after_the_outcome() {
        let mut scan = LibraryScan::default();
        assert_eq!(scan.notice(0), None);
        let (tx, rx) = std::sync::mpsc::channel();
        scan.pending = Some(rx);
        scan.poll(1_000);
        assert_eq!(scan.notice(1_000), Some(SCANNING), "visible in-app, not a system toast");
        tx.send(Outcome { accepted: 1, refused: 0, failed: 0 }).unwrap();
        scan.poll(2_000);
        assert_eq!(scan.notice(2_000), Some("Đã quét xong"));
        assert_eq!(scan.notice(2_000 + NOTICE_MS - 1), Some("Đã quét xong"));
        assert_eq!(scan.notice(2_000 + NOTICE_MS), None, "then it goes away");
    }

    #[test]
    fn a_landed_outcome_owes_a_refetch_now_and_one_more_later() {
        let mut scan = LibraryScan::default();
        assert!(!scan.poll(1_000).refetch_owed, "nothing running, nothing owed");
        let (tx, rx) = std::sync::mpsc::channel();
        scan.pending = Some(rx);
        assert!(!scan.poll(1_000).refetch_owed, "still scanning");
        tx.send(Outcome { accepted: 2, refused: 0, failed: 0 }).unwrap();
        assert!(scan.poll(2_000).refetch_owed, "the commands landed: reload Home");
        assert!(!scan.poll(2_000 + RESCAN_REFETCH_MS - 1).refetch_owed, "the second refetch waits");
        assert!(scan.poll(2_000 + RESCAN_REFETCH_MS).refetch_owed, "and then comes due once");
        assert!(!scan.poll(2_000 + RESCAN_REFETCH_MS + 1).refetch_owed, "once only");
    }
    #[test]
    fn scanning_notice_stays_the_whole_scan_and_each_change_asks_for_a_frame() {
        let mut scan = LibraryScan::default();
        let (tx, rx) = std::sync::mpsc::channel();
        scan.pending = Some(rx);
        // A scan far longer than NOTICE_MS: every poll re-arms the expiry, so
        // the pill never lapses mid-scan, and no frame is owed while the text
        // stands (the presented buffer already shows it).
        assert!(scan.poll(60_000).notice_changed, "scanning appears: present");
        for t in [64_000, 90_000, 600_000] {
            assert!(!scan.poll(t).notice_changed, "same text at {t}: no frame owed");
            assert_eq!(scan.notice(t), Some(SCANNING), "still up at {t}");
        }
        tx.send(Outcome { accepted: 1, refused: 0, failed: 0 }).unwrap();
        let landed = scan.poll(601_000);
        assert!(landed.refetch_owed && landed.notice_changed, "outcome replaces scanning: present");
        assert_eq!(scan.notice(601_000 + NOTICE_MS - 1), Some("Đã quét xong"));
        assert!(!scan.poll(601_000 + NOTICE_MS - 1).notice_changed);
        assert!(scan.poll(601_000 + NOTICE_MS).notice_changed, "expiry clears it: present");
        assert_eq!(scan.notice(601_000 + NOTICE_MS), None);
        assert!(!scan.poll(601_000 + NOTICE_MS + 1).notice_changed, "once only");
    }
}

/// Draw the notice pill top-centre, over everything. Same opaque ground as
/// the lab read-out so it survives a bright backdrop.
pub(crate) fn draw_notice(message: &str) {
    use plx_ui::label::Label;
    use plx_ui::{theme, Painter, Rect};
    let w = 640.0;
    let r = Rect::new((plx_ui::consts::SCR_W - w) / 2.0, 120.0, w, 72.0);
    let p = Painter::root();
    p.rect(r, 36.0, theme::PANEL_TOP, theme::PANEL_BOT, 0.0);
    if let Ok(cs) = std::ffi::CString::new(message) {
        Label::new(cs.as_ptr(), theme::size::BODY, theme::TEXT_PRIMARY).bold().draw(
            p,
            Rect::new(r.x + 24.0, r.y + 18.0, r.w - 48.0, 36.0),
        );
    }
}
