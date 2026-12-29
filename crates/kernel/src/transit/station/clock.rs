//! Station timing is independent of the pedestrian profile. Derive only
//! one compact rule per station pair, never a new column per street edge.
use super::{Link, TransitLayer};
use std::sync::Arc;

/// How to charge GTFS pathways in detailed routing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathwayTiming {
    /// Round each link up, using a second per step for untimed stairs
    /// without a declared length. Every link costs at least a second.
    #[default]
    PerStep,
    /// Use positive length, then positioned endpoints, then 0.4 metres
    /// per step in either direction. Keep a minimum for missing spans.
    WalkSpeed,
    /// Compare with OTP 2.10. Count-only descents and unmeasured gates
    /// can take zero seconds. Allow 90 seconds to board a lift, assuming
    /// one level when both the travel time and level span are unavailable.
    Otp,
}

/// The native walking tables use integer millimetres per second. Keep
/// full speed for duration division on fractional pathways, including in
/// every cache key that can retain their result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rate {
    pub timing: PathwayTiming,
    pub mms: i32,
    speed_bits: u64,
}

impl Rate {
    pub fn per_step(mms: i32) -> Self {
        Self {
            mms,
            ..Self::default()
        }
    }

    pub fn new(kmh: f64, timing: PathwayTiming) -> Self {
        let speed = kmh * 5.0 / 18.0;
        Self {
            timing,
            mms: (speed as f32 * 1000.) as i32,
            speed_bits: if timing == PathwayTiming::PerStep {
                0
            } else {
                speed.to_bits()
            },
        }
    }

    pub fn fractional(self) -> bool {
        self.timing != PathwayTiming::PerStep
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Clock {
    Native,
    Length(f64),
    Coordinates(f64),
    Parent { mm: f64, steps: i32 },
    Steps(i32),
    Lift(i32),
    Levels(f64),
}

impl Clock {
    /// None delegates to the compiled whole-second cost. Zero is a
    /// meaningful override only in the explicit comparison model.
    pub fn charge(self, rate: Rate, reverse: bool) -> Option<(u64, &'static str)> {
        if !rate.fractional() {
            return None;
        }
        let otp = rate.timing == PathwayTiming::Otp;
        let (mm, source) = match self {
            Self::Native => return None,
            Self::Lift(seconds) if !otp && seconds > 0 => return None,
            Self::Levels(delta) => {
                return Some(((90 + (delta * 20.) as u64) * 1000, "lift_levels"))
            }
            Self::Lift(0) => return Some((110_000, "lift_estimate")),
            Self::Lift(seconds) => {
                return Some(((90 + seconds as u64) * 1000, "traversal_time_with_wait"))
            }
            Self::Length(mm) => (mm, "length"),
            Self::Coordinates(mm) => (mm, "coordinates"),
            Self::Parent { mm, .. } if otp => (mm, "parent_coordinates"),
            Self::Steps(n) | Self::Parent { steps: n, .. } => {
                let signed = if reverse { -n } else { n };
                if otp && signed <= 0 {
                    return Some((0, "zero_time"));
                }
                if signed == 0 {
                    return Some((1000, "minimum"));
                }
                (400.0 * f64::from(signed.unsigned_abs()), "stair_count")
            }
        };
        let ms = (mm / f64::from_bits(rate.speed_bits)) as u64;
        Some((
            ms.clamp(u64::from(!otp), u64::from(u32::MAX) * 1000),
            source,
        ))
    }
}

impl TransitLayer {
    pub(crate) fn station_clocks(&self) -> Arc<[Clock]> {
        self.paths.links.iter().map(|p| self.clock(p)).collect()
    }

    pub(super) fn clock(&self, p: &Link) -> Clock {
        if p.mode == 5 {
            if p.levels > 0. {
                return Clock::Levels(p.levels);
            }
            return Clock::Lift(p.seconds);
        }
        if p.timed || p.mode == 0 {
            return Clock::Native;
        }
        if p.measured && p.length_m > 0. {
            return Clock::Length(if self.paths.legacy {
                f64::from(p.length_mm())
            } else {
                p.length_m * 1000.
            });
        }
        let from = p.from as usize;
        let to = p.to as usize;
        // Keep the unrounded spherical span for pricing. The distance
        // budget still uses the stored physical length in millimetres.
        let (lat, lon) = (&self.stop_lat, &self.stop_lon);
        let a = lat[from].to_radians();
        let b = lat[to].to_radians();
        let dl = (lon[to] - lon[from]).to_radians();
        let h = ((a - b) / 2.).sin().powi(2) + a.cos() * b.cos() * (dl / 2.).sin().powi(2);
        let d = 2. * 6_371_010. * h.sqrt().min(1.).asin();
        if d > 0.0 {
            let mm = d * 1000.;
            return if self.paths.positioned(p) {
                Clock::Coordinates(mm)
            } else {
                // Only the explicit comparison model may price a walk
                // from a parent anchor. Never supply geometry or claim
                // a known distance for the unlocated indoor endpoint.
                Clock::Parent { mm, steps: p.steps }
            };
        }
        Clock::Steps(p.steps)
    }
}

impl crate::StreetNetwork {
    /// Only call on a checked PATHWAY pair. Bit zero denotes passenger
    /// direction, also in a reverse street search.
    #[inline]
    pub(crate) fn pathway_ms(&self, edge: usize, rate: Rate) -> Option<i64> {
        let index = (-1 - self.pair_way.get(edge / 2)) as usize;
        self.station_clocks
            .get(index)?
            .charge(rate, edge & 1 != 0)
            .map(|(ms, _)| ms as i64)
    }
}
