//! Stable chronological merge of fixed times and frequency periods.
//! A fixed trip never needs a heap operation. Each repeating period has
//! one cursor. Zero-duration work at an instant precedes positive work.
use super::Series;
use std::cmp::Reverse;
use std::collections::BinaryHeap;

type Occurrence = (i32, bool, u32);

pub(super) fn departures(runs: &[Series]) -> impl Iterator<Item = (i32, usize)> + '_ {
    let mut fixed = Vec::new();
    let mut periods = BinaryHeap::<Reverse<Occurrence>>::new();
    for (i, s) in runs.iter().enumerate() {
        let event = (s.first, s.running != 0, i as u32);
        if s.count == 1 {
            fixed.push(event)
        } else {
            periods.push(Reverse(event))
        }
    }
    fixed.sort_unstable();
    let mut once = fixed.into_iter().peekable();
    std::iter::from_fn(move || {
        let (time, _, i) = match periods.peek_mut() {
            None => once.next()?,
            Some(mut first) => {
                let key = first.0;
                if once.peek().is_some_and(|&other| other < key) {
                    once.next()?
                } else {
                    let s = runs[key.2 as usize];
                    if s.last() == key.0 {
                        std::collections::binary_heap::PeekMut::pop(first);
                    } else {
                        *first = Reverse((key.0 + s.step, key.1, key.2));
                    }
                    key
                }
            }
        };
        Some((time, i as usize))
    })
}
