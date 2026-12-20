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
//! Feedback is the television's own toast, in the owner's words (no Vietnamese
//! locale ships; `Mới thêm` and the exit confirmation set the precedent).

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

/// Raise `message` off the frame thread (the toast call blocks for an LS2
/// round trip, `clock_notice::send`'s rule).
fn toast(message: &'static str) {
    plx_base::task::spawn_small("library scan toast", move || {
        let outcome = plx_os::tv::toast::toast(message);
        plx_base::eventlog::log(&format!("library scan: toast {outcome:?}"));
    });
}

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
}

impl LibraryScan {
    /// The press: start a scan, or say the one already running is still going.
    pub(crate) fn start(&mut self) {
        if self.pending.is_some() {
            toast(SCANNING);
            return;
        }
        let clients = household_clients();
        if clients.is_empty() {
            toast(outcome_message(Outcome::default()));
            return;
        }
        toast(SCANNING);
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
            toast(outcome_message(Outcome::default()));
        }
    }

    /// One frame's look. `true` = Home's lists are owed a refetch now: the
    /// scan commands just landed, or the delayed second refetch came due.
    pub(crate) fn poll(&mut self, now: u32) -> bool {
        let mut owed = false;
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(outcome) => {
                    self.pending = None;
                    toast(outcome_message(outcome));
                    self.refetch_at = Some(now.wrapping_add(RESCAN_REFETCH_MS));
                    owed = true;
                }
                Err(TryRecvError::Disconnected) => {
                    self.pending = None;
                    toast(outcome_message(Outcome::default()));
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.refetch_at.is_some_and(|at| now.wrapping_sub(at) < u32::MAX / 2) {
            self.refetch_at = None;
            owed = true;
        }
        owed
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
    fn a_landed_outcome_owes_a_refetch_now_and_one_more_later() {
        let mut scan = LibraryScan::default();
        assert!(!scan.poll(1_000), "nothing running, nothing owed");
        let (tx, rx) = std::sync::mpsc::channel();
        scan.pending = Some(rx);
        assert!(!scan.poll(1_000), "still scanning");
        tx.send(Outcome { accepted: 2, refused: 0, failed: 0 }).unwrap();
        assert!(scan.poll(2_000), "the commands landed: reload Home");
        assert!(!scan.poll(2_000 + RESCAN_REFETCH_MS - 1), "the second refetch waits");
        assert!(scan.poll(2_000 + RESCAN_REFETCH_MS), "and then comes due once");
        assert!(!scan.poll(2_000 + RESCAN_REFETCH_MS + 1), "once only");
    }
}
