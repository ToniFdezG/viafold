//! Independent, exhaustive schedule witness on VIGO's two-ride fixture.
//! No shared routing code. No walking, boarding margin or frequency model.
//! The conditions here exercise inclusive bounds in both directions.

const EIGHT: u32 = 8 * 3600;
const RIDES: [(char, char, u32, u32); 2] = [
    ('A', 'X', EIGHT, EIGHT + 600),
    ('X', 'B', EIGHT + 900, EIGHT + 1800),
];

/// Return boarding and alighting in seconds on the same service day.
pub fn reference(arrive_by: bool, at_s: u32) -> Option<(u32, u32)> {
    let mut pairs = Vec::new();
    for (a, x, depart, transfer) in RIDES {
        for (y, b, connect, arrive) in RIDES {
            if a == 'A'
                && b == 'B'
                && x == y
                && transfer <= connect
                && if arrive_by {
                    arrive <= at_s
                } else {
                    depart >= at_s
                }
            {
                pairs.push((depart, arrive));
            }
        }
    }
    if arrive_by {
        pairs.into_iter().max_by_key(|r| r.0)
    } else {
        pairs.into_iter().min_by_key(|r| r.1)
    }
}

#[test]
fn schedule_bounds_are_inclusive_to_the_second() {
    let arrival = EIGHT + 30 * 60;
    let service = Some((EIGHT, arrival));
    assert_eq!(reference(false, EIGHT), service);
    assert_eq!(reference(false, EIGHT + 1), None);
    assert_eq!(reference(true, arrival), service);
    assert_eq!(reference(true, arrival - 1), None);
}
