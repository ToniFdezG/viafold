//! Sparse site columns in demand order. Conversion from a minute matrix
//! never materializes a second dense matrix or a sorted list of triples.
use crate::RouteError;

type Result<T> = std::result::Result<T, RouteError>;

#[derive(Debug, Clone)]
enum Column {
    // All u32 values are representable. Missing costs occupy no entry.
    Minutes(Vec<(u32, u32)>),
    Seconds(Vec<(u32, u32)>),
    // Keep fractional costs exactly without padding each pair to 16 bytes.
    Decimal { rows: Vec<u32>, times: Vec<f64> },
}

impl Column {
    fn len(&self) -> usize {
        match self {
            Self::Minutes(v) | Self::Seconds(v) => v.len(),
            Self::Decimal { rows, .. } => rows.len(),
        }
    }

    fn entries(&self) -> impl Iterator<Item = (u32, f64)> + '_ {
        (0..self.len()).map(move |k| match self {
            Self::Minutes(v) => (v[k].0, f64::from(v[k].1)),
            Self::Seconds(v) => (v[k].0, f64::from(v[k].1) / 60.0),
            Self::Decimal { rows, times } => (rows[k], times[k]),
        })
    }

    fn get(&self, row: u32) -> Option<f64> {
        match self {
            Self::Minutes(v) => v
                .binary_search_by_key(&row, |p| p.0)
                .ok()
                .map(|k| f64::from(v[k].1)),
            Self::Seconds(v) => v
                .binary_search_by_key(&row, |p| p.0)
                .ok()
                .map(|k| f64::from(v[k].1) / 60.0),
            Self::Decimal { rows, times } => rows.binary_search(&row).ok().map(|k| times[k]),
        }
    }
}

/// Travel costs from demand points (rows) to sites (columns), in minutes.
/// Only reachable pairs are stored. Use the same time units for the table,
/// cutoffs and any unreachable penalty. Existing sites are ordinary columns.
#[derive(Debug, Clone)]
pub struct CostTable {
    demand: usize,
    columns: Vec<Column>,
    max_minutes: f64,
}

impl PartialEq for CostTable {
    fn eq(&self, other: &Self) -> bool {
        self.n_demand() == other.n_demand()
            && self.n_sites() == other.n_sites()
            && self
                .columns
                .iter()
                .zip(&other.columns)
                .all(|(a, b)| a.entries().eq(b.entries()))
    }
}

fn dimensions(n: usize, m: usize) -> Result<()> {
    if n > u32::MAX as usize || m > u32::MAX as usize {
        return Err(RouteError::Invalid(
            "cost table axes must fit in 32 bits".into(),
        ));
    }
    Ok(())
}

fn rectangular(n: usize, m: usize, len: usize) -> Result<()> {
    dimensions(n, m)?;
    if n.checked_mul(m) != Some(len) {
        return Err(RouteError::Invalid(format!(
            "a cost table of {n} demand points and {m} sites needs {} times, got {len}",
            n.saturating_mul(m)
        )));
    }
    Ok(())
}

/// Construct a cost table from borrowed matrix rows. Push each row exactly
/// once in demand order. The builder retains only present integer costs.
#[derive(Debug)]
pub struct MinuteRows(CostTable);

impl MinuteRows {
    /// Start a stream with a fixed number of destinations.
    pub fn new(sites: usize) -> Result<Self> {
        dimensions(0, sites)?;
        Ok(Self(CostTable {
            demand: 0,
            columns: (0..sites).map(|_| Column::Minutes(Vec::new())).collect(),
            max_minutes: 0.0,
        }))
    }

    /// Append the next row. A rejected row leaves the builder unchanged.
    pub fn push(&mut self, row: &[Option<u32>]) -> Result<()> {
        if row.len() != self.0.n_sites() || self.0.demand == u32::MAX as usize {
            return Err(RouteError::Invalid(
                "invalid row width or too many cost rows".into(),
            ));
        }
        let i = self.0.demand as u32;
        for (c, &t) in self.0.columns.iter_mut().zip(row) {
            if let Some(t) = t {
                let Column::Minutes(values) = c else {
                    unreachable!()
                };
                values.push((i, t));
                self.0.max_minutes = self.0.max_minutes.max(f64::from(t));
            }
        }
        self.0.demand += 1;
        Ok(())
    }

    /// Finish without copying the stored pairs.
    pub fn finish(self) -> CostTable {
        self.0
    }
}

/// Integer-second counterpart of [MinuteRows]. Values are kept in seconds
/// until read. All [CostTable] methods express time in fractional minutes.
#[derive(Debug)]
pub struct SecondRows(MinuteRows);

impl SecondRows {
    /// Start a stream with a fixed number of destinations.
    pub fn new(sites: usize) -> Result<Self> {
        MinuteRows::new(sites).map(Self)
    }

    /// Append one demand row, in seconds. Missing pairs remain unreachable.
    pub fn push(&mut self, seconds: &[Option<u32>]) -> Result<()> {
        self.0.push(seconds)
    }

    /// Relabel the integer columns without reallocating their values.
    pub fn finish(self) -> CostTable {
        let mut table = self.0.finish();
        table.max_minutes /= 60.0;
        for column in &mut table.columns {
            if let Column::Minutes(values) = column {
                *column = Column::Seconds(std::mem::take(values));
            }
        }
        table
    }
}

impl CostTable {
    /// Convert one integer-minute matrix, in row-major order. Missing entries
    /// stay unreachable. Exactly one value is required per pair.
    pub fn from_minutes(n: usize, m: usize, minutes: &[Option<u32>]) -> Result<Self> {
        rectangular(n, m, minutes.len())?;
        let mut builder = MinuteRows::new(m)?;
        if m == 0 {
            builder.0.demand = n;
        } else {
            // The input is already resident. Count once so many columns
            // do not grow at once at the same power-of-two boundary.
            let mut lengths = vec![0usize; m];
            for row in minutes.chunks_exact(m) {
                for (n, x) in lengths.iter_mut().zip(row) {
                    *n += usize::from(x.is_some());
                }
            }
            for (column, count) in builder.0.columns.iter_mut().zip(lengths) {
                if let Column::Minutes(values) = column {
                    values.reserve_exact(count);
                }
            }
            for row in minutes.chunks_exact(m) {
                builder.push(row)?;
            }
        }
        Ok(builder.finish())
    }

    /// Convert fractional minutes in row-major order. NaN and positive
    /// infinity denote missing pairs. Negative costs are invalid.
    pub fn from_dense(n: usize, m: usize, minutes: &[f64]) -> Result<Self> {
        rectangular(n, m, minutes.len())?;
        let mut table = Self::decimal(n, m);
        if m > 0 {
            for (i, row) in minutes.chunks_exact(m).enumerate() {
                for (j, &t) in row.iter().enumerate() {
                    if t.is_finite() || t < 0.0 {
                        table.add(i as u32, j, t)?;
                    }
                }
            }
        }
        Ok(table)
    }

    /// Convert sparse (demand, site, minutes) triples. Axes are zero based.
    /// Input order is immaterial. Two finite costs for the same pair are
    /// ambiguous and rejected. Missing and negative costs follow [Self::from_dense].
    pub fn from_pairs(
        n: usize,
        m: usize,
        demand: &[u32],
        site: &[u32],
        minutes: &[f64],
    ) -> Result<Self> {
        dimensions(n, m)?;
        if demand.len() != site.len() || site.len() != minutes.len() {
            return Err(RouteError::Invalid(
                "supply as many demand and site indices as costs".into(),
            ));
        }
        let mut order = Vec::new();
        for (k, &t) in minutes.iter().enumerate() {
            if demand[k] as usize >= n {
                return Err(RouteError::Invalid(format!(
                    "invalid demand point {} at pair {k}",
                    demand[k]
                )));
            }
            if site[k] as usize >= m {
                return Err(RouteError::Invalid(format!(
                    "invalid site {} at pair {k}",
                    site[k]
                )));
            }
            if t < 0.0 {
                return Err(RouteError::Invalid(format!("negative cost at pair {k}")));
            }
            if t.is_finite() {
                order.push(k);
            }
        }
        // A single ordering also makes duplicate checks and tie breaks deterministic.
        if !order.is_sorted_by_key(|&k| demand[k]) {
            order.sort_unstable_by_key(|&k| demand[k]);
        }
        let mut table = Self::decimal(n, m);
        for k in order {
            table.add(demand[k], site[k] as usize, minutes[k])?;
        }
        Ok(table)
    }

    fn decimal(n: usize, m: usize) -> Self {
        Self {
            demand: n,
            columns: (0..m)
                .map(|_| Column::Decimal {
                    rows: Vec::new(),
                    times: Vec::new(),
                })
                .collect(),
            max_minutes: 0.0,
        }
    }

    fn add(&mut self, i: u32, j: usize, t: f64) -> Result<()> {
        if t < 0.0 {
            return Err(RouteError::Invalid(format!(
                "negative cost for demand point {i}, site {j}"
            )));
        }
        let Column::Decimal { rows, times } = &mut self.columns[j] else {
            unreachable!()
        };
        if rows.last() == Some(&i) {
            return Err(RouteError::Invalid(format!(
                "cost for demand point {i}, site {j} given more than once"
            )));
        }
        rows.push(i);
        times.push(t);
        self.max_minutes = self.max_minutes.max(t);
        Ok(())
    }

    /// Number of demand points, including those with no reachable site.
    pub fn n_demand(&self) -> usize {
        self.demand
    }
    /// Number of facilities and candidate sites.
    pub fn n_sites(&self) -> usize {
        self.columns.len()
    }
    /// Number of stored, reachable pairs.
    pub fn n_pairs(&self) -> usize {
        self.columns.iter().map(Column::len).sum()
    }
    /// Cost in minutes, or None for a missing pair or out-of-range index.
    pub fn get(&self, demand: usize, site: usize) -> Option<f64> {
        self.columns.get(site)?.get(u32::try_from(demand).ok()?)
    }
    /// Largest finite cost, or zero when no pair is reachable.
    pub fn max_minutes(&self) -> f64 {
        self.max_minutes
    }

    pub(super) fn site(&self, j: usize) -> impl Iterator<Item = (u32, f64)> + '_ {
        self.columns[j].entries()
    }
    pub(super) fn whole_minutes(&self) -> bool {
        matches!(self.columns.first(), Some(Column::Minutes(_)))
    }
}
