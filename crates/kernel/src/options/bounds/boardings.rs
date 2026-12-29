//! Minimum number of boardings in the relaxed timetable. Time, walk
//! duration and dwell do not affect this dimension. Each new platform
//! enters the queue once, in nondecreasing boarding order.
use super::{Graph, Network, StopLeg, StopRows, INF, RIDES};

pub(super) fn fill(net: &Network, graph: &Graph, egress: &[StopLeg], bounds: &mut StopRows) {
    if egress.is_empty() {
        return;
    }
    let patterns = &net.layer.patterns;
    // A continuation can expose an earlier pattern without an extra
    // boarding. Resolve this stack before advancing the stop queue.
    let mut through = Vec::new();
    let mut reached = vec![0u32; patterns.len()];
    let mut queue = Vec::new();
    for end in egress {
        discover(bounds, &mut queue, end.stop, 0);
    }
    let mut head = 0;
    while let Some(&stop) = queue.get(head) {
        head += 1;
        let rides = bounds.off[stop as usize][RIDES] + 1;
        if rides as usize > net.cfg.max_rides {
            break;
        }
        let mut calls = graph.vehicles.pos_of_stop[stop as usize]
            .iter()
            .copied()
            .filter(|&(p, j)| patterns[p as usize].dropoffs[j as usize]);
        while let Some((p, j)) = through.pop().or_else(|| calls.next()) {
            let from = &mut reached[p as usize];
            if j <= *from {
                continue;
            }
            let first = std::mem::replace(from, j);
            // The first nonempty prefix also reaches the previous
            // vehicle's last call without alighting or boarding again.
            if first == 0 {
                for prior in net.links.previous(p) {
                    let end = patterns[prior as usize].stops.len() - 1;
                    through.push((prior, end as u32));
                }
            }
            // No later visit can reduce the cost of a pickup already
            // seen on this pattern. Scan only newly exposed positions.
            let pattern = &patterns[p as usize];
            for i in first as usize..j as usize {
                if !pattern.pickups[i] {
                    continue;
                }
                let s = pattern.stops[i];
                let on = &mut bounds.on[s as usize][RIDES];
                if *on != INF {
                    continue;
                }
                *on = rides;
                discover(bounds, &mut queue, s, rides);
                for &(origin, _) in graph.rev_transfers.row(s as usize) {
                    discover(bounds, &mut queue, origin, rides);
                }
            }
        }
    }
}

#[inline]
fn discover(bounds: &mut StopRows, queue: &mut Vec<u32>, stop: u32, rides: i32) {
    let off = &mut bounds.off[stop as usize][RIDES];
    if *off == INF {
        *off = rides;
        queue.push(stop);
    }
}
