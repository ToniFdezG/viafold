//! Reverse probes for one worker's current destination. The first pair
//! uses its own access to prune. A second pair can prepare a shared row.
//! Every proposed second still goes through forward refinement.
use super::{JourneyScan, JourneyWindow, RouteError};
use crate::options::search::DepartureTable;

const MAX_ROWS: usize = 64;
const MAX_BYTES: usize = 512 * 1024;
const BYTES_PER_STOP: usize = 2 * size_of::<i32>();

#[derive(Default)]
pub(super) struct Rows {
    entries: Vec<(JourneyWindow, bool, Option<DepartureTable>)>,
    bytes: usize,
}

impl Rows {
    /// Each row can replace the static distance lower bounds for a
    /// pure deadline batch. Count both policies when a strict miss may
    /// trigger a second search. If the estimate is too large, keep the
    /// original bounds and opportunistically use rows that do fit.
    pub(super) fn covers(sn: &crate::options::search::Network, windows: &[JourneyWindow]) -> bool {
        let policies = if sn.cfg.timing.allow_estimates { 1 } else { 2 };
        let count = windows.len().saturating_mul(policies);
        count > 0
            && count <= MAX_ROWS
            && sn.layer.n_stops() <= MAX_BYTES / BYTES_PER_STOP / count
            && windows
                .iter()
                .all(|w| w.arrive_by && w.start_s < w.deadline_s)
            && sn.graph.is_some()
            && sn.links.sources().next().is_none()
            && sn.runs.iter().flatten().all(|r| r.freq.is_empty())
    }

    fn fits(&self, stops: usize) -> bool {
        self.entries.len() < MAX_ROWS && stops <= (MAX_BYTES - self.bytes) / BYTES_PER_STOP
    }

    // One destination owns these rows for exactly one dispatch. Its
    // service index, costs, exit walks and ride limit never change.
    // The strict search and its relaxed fallback differ in eligibility.
    pub(super) fn predict(
        &mut self,
        scan: &JourneyScan,
        w: &JourneyWindow,
    ) -> Result<(Option<i32>, Option<&DepartureTable>), RouteError> {
        let sn = scan.sn;
        let cancel = &scan.planner.p.cancel;
        cancel.check()?;
        let timing = sn.cfg.timing;
        let allow = timing.allow_estimates;
        let stops = sn.layer.n_stops();
        let entry = if let Some(i) = self
            .entries
            .iter()
            .position(|(key, a, _)| key == w && *a == allow)
        {
            &self.entries[i].2
        } else {
            if !self.fits(stops) {
                return Ok((scan.single_hint(w)?, None));
            }
            let row = sn.departure_table(scan.egress, w.start_s, w.deadline_s, cancel)?;
            if row.is_some() {
                self.bytes += stops * BYTES_PER_STOP;
            }
            self.entries.push((*w, allow, row));
            &self.entries.last().expect("inserted row").2
        };
        let hint = entry.as_ref().and_then(|row| {
            row.hint(
                scan.access,
                scan.direct.map(|d| d.0),
                w.start_s,
                w.deadline_s,
                timing.board_slack_s,
            )
        });
        Ok((hint, entry.as_ref()))
    }
}

impl JourneyScan<'_> {
    pub(super) fn single_hint(&self, w: &JourneyWindow) -> Result<Option<i32>, RouteError> {
        self.sn.departure_hint(
            self.access,
            self.egress,
            self.direct.map(|d| d.0),
            w.start_s,
            w.deadline_s,
            &self.planner.p.cancel,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charge_each_clock_and_bound_empty_rows() {
        let mut rows = Rows::default();
        assert!(rows.fits(MAX_BYTES / BYTES_PER_STOP));
        assert!(!rows.fits(usize::MAX));
        rows.bytes = MAX_BYTES - 1;
        assert!(!rows.fits(1));
        let w = JourneyWindow {
            start_s: 0,
            deadline_s: 90,
            arrive_by: true,
        };
        rows.entries.resize_with(MAX_ROWS, || (w, true, None));
        assert!(!rows.fits(0));
    }
}
