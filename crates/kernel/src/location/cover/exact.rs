//! Optional branch and bound for uncapacitated maximum coverage.
//! A bit denotes a candidate, never a demand row. At most 64 choices can
//! be made, so depth and the extra space per row are independent of budget.
use super::{Cover, RouteError};
use crate::CancelToken;

struct Search<'a> {
    masks: Vec<u64>,
    fixed: &'a [bool],
    weights: &'a [f64],
    best: f64,
    replacement: Option<u64>,
    visited: u64,
    limit: u64,
    cancel: &'a CancelToken,
}

impl Search<'_> {
    fn visit(&mut self, open: u64, remaining: u64, budget: usize) -> Result<(), RouteError> {
        self.cancel.check()?;
        if self.visited == self.limit {
            return Err(RouteError::Invalid(
                "exact coverage node limit reached without a proof".into(),
            ));
        }
        self.visited += 1;
        // A row reachable from any remaining candidate can contribute at
        // most its full weight. Evaluate both sums in original row order.
        // Adding nonnegative terms preserves the bound even in floating point.
        let (mut value, mut upper) = (0.0, 0.0);
        for (i, &mask) in self.masks.iter().enumerate() {
            if self.fixed[i] || mask & open != 0 {
                value += self.weights[i];
                upper += self.weights[i];
            } else if mask & remaining != 0 {
                upper += self.weights[i];
            }
        }
        if value > self.best {
            self.best = value;
            self.replacement = Some(open);
        }
        if budget == 0 || upper <= self.best || remaining == 0 {
            return Ok(());
        }
        if remaining.count_ones() as usize <= budget {
            self.best = upper;
            self.replacement = Some(open | remaining);
            return Ok(());
        }
        let bit = remaining & remaining.wrapping_neg();
        let rest = remaining ^ bit;
        self.visit(open | bit, rest, budget - 1)?;
        if upper > self.best {
            self.visit(open, rest, budget)?;
        }
        Ok(())
    }
}

pub(super) fn prove(
    c: &mut Cover<'_>,
    chosen: &mut Vec<usize>,
    limit: u64,
) -> Result<u64, RouteError> {
    let p = c.p;
    let mut masks = vec![0u64; p.demand.len()];
    let mut remaining = 0;
    for (bit, &site) in p.candidates.iter().enumerate() {
        p.params.cancel.check()?;
        for i in c.covered_by(site) {
            if !c.fixed[i] && p.demand[i] > 0.0 {
                masks[i] |= 1u64 << bit;
                remaining |= 1u64 << bit;
            }
        }
    }
    let mut search = Search {
        masks,
        fixed: &c.fixed,
        weights: p.demand,
        best: c.covered(),
        replacement: None,
        visited: 0,
        limit,
        cancel: &p.params.cancel,
    };
    search.visit(0, remaining, p.params.n_facilities)?;
    let (visited, replacement) = (search.visited, search.replacement);
    if let Some(selected) = replacement {
        chosen.clear();
        c.count.fill(0);
        c.who.fill(0);
        for (bit, &j) in p.candidates.iter().enumerate() {
            if selected & (1u64 << bit) != 0 {
                c.open(j, chosen.len());
                chosen.push(j);
            }
        }
    }
    Ok(visited)
}
