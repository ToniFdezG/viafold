//! Independent, literal pricing of short sequences. All amounts are cents.
use super::paired;
use crate::fares::{incremental::FareModel, FareState};
use crate::fares::{setup_fare_structure, FareBounds, FareCalculator, FareProgress};
use crate::{FarePerTransfer, FarePerType, TransitLayer};

const TYPES: [usize; 4] = [0, 1, 1, 2];
const CHARGES: [i32; 4] = [250, 300, 499, 0];
const BASE: [i32; 3] = [250, 360, 150];
const PAIRS: [[Option<i32>; 3]; 3] = [
    [None, Some(325), None],
    [Some(800), Some(410), Some(0)],
    [Some(150), None, Some(10)],
];

struct Rules {
    cap: Option<i32>,
    transfers: i32,
    unlimited: bool,
    same: bool,
}

impl Rules {
    fn calculator(&self, layer: &TransitLayer) -> FareCalculator {
        let mut policy = setup_fare_structure(layer, 2.50, "GENERIC").unwrap();
        let kind = |i: usize| Some(format!("type{i}"));
        policy.max_discounted_transfers = f64::from(self.transfers);
        policy.transfer_time_allowance = 2.;
        policy.fare_cap = self.cap.map_or(f64::INFINITY, |c| f64::from(c) / 100.);
        policy.fares_per_type = BASE
            .iter()
            .enumerate()
            .map(|(i, &price)| FarePerType {
                fare_type: kind(i),
                fare: f64::from(price) / 100.,
                unlimited_transfers: self.unlimited && i == 1,
                allow_same_route_transfer: self.same,
                use_route_fare: true,
            })
            .collect();
        policy.fares_per_transfer.clear();
        for (i, row) in PAIRS.iter().enumerate() {
            for (j, &price) in row.iter().enumerate() {
                if let Some(price) = price {
                    policy.fares_per_transfer.push(FarePerTransfer {
                        first_leg: kind(i),
                        second_leg: kind(j),
                        fare: f64::from(price) / 100.,
                    });
                }
            }
        }
        assert_eq!(layer.n_patterns(), 4);
        for (i, &r) in layer.pattern_route.iter().enumerate() {
            let rule = &mut policy.fares_per_route[r as usize];
            rule.fare_type = kind(TYPES[i]);
            rule.route_fare = f64::from(CHARGES[i]) / 100.;
        }
        FareCalculator::new(&policy, layer).unwrap()
    }

    fn price(&self, rides: &[(i32, i32)]) -> FareBounds {
        let mut due = 0;
        let mut left = self.transfers;
        let mut start = 0;
        for (i, &(pattern, time)) in rides.iter().enumerate() {
            let line = pattern as usize;
            if i > 0 {
                let previous = rides[i - 1].0 as usize;
                let (a, b) = (TYPES[previous], TYPES[line]);
                if self.unlimited && a == 1 && b == 1 {
                    continue;
                }
                if let Some(joint) = PAIRS[a][b] {
                    if left > 0 && (line != previous || self.same) && time - start <= 120 {
                        due += joint - CHARGES[previous];
                        start = time;
                        left -= 1;
                        continue;
                    }
                }
            }
            due += CHARGES[line];
            start = time;
        }
        let paid = self.cap.map_or(due, |c| due.min(c));
        if rides.is_empty() || left == 0 {
            return FareBounds {
                paid,
                number: 0,
                expiration: 0,
                value: 0,
            };
        }
        let &(last, time) = rides.last().unwrap();
        let kind = TYPES[last as usize];
        let value = PAIRS[kind]
            .iter()
            .enumerate()
            .filter_map(|(i, pair)| pair.map(|joint| BASE[kind] + BASE[i] - joint))
            .fold(0, i32::max);
        FareBounds {
            paid,
            value,
            number: left,
            expiration: if rides.len() == 1 { 119 } else { time + 120 },
        }
    }

    fn check(&self, layer: &TransitLayer) {
        let calc = self.calculator(layer);
        let model = FareModel::new(&calc, &crate::CancelToken::new()).unwrap();
        for gap in [119, 120, 121] {
            for mut sequence in 0..4usize.pow(4) {
                let mut state = FareState::default();
                let mut progress = FareProgress::default();
                let mut rides = [(0, 0); 4];
                for len in 0..=4 {
                    if len > 0 {
                        let time = 300 + gap * (len as i32 - 1);
                        let pattern = (sequence % 4) as i32;
                        sequence /= 4;
                        rides[len - 1] = (pattern, time);
                        state = model.step(&state, pattern, time);
                        progress = calc.ride(&progress, pattern, time);
                    }
                    let expected = self.price(&rides[..len]);
                    assert_eq!(calc.fare(rides[..len].iter().copied()), expected);
                    assert_eq!(calc.bounds(&progress), expected);
                    assert_eq!(model.total(&state), expected.paid);
                }
            }
        }
    }
}

#[test]
fn compare_every_prefix_at_the_previous_exact_and_next_second() {
    let net = paired();
    for cap in [None, Some(625)] {
        for transfers in [0, 1, 3] {
            for unlimited in [false, true] {
                for same in [false, true] {
                    Rules {
                        cap,
                        transfers,
                        unlimited,
                        same,
                    }
                    .check(net.transit().unwrap());
                }
            }
        }
    }
}
