//! The graph owns its exact pattern distances. Query clocks, bands,
//! schedules and preferences never change a stop or a shape on this graph.
use crate::{Network, TransitLayer};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

type Metres = OnceLock<Option<f64>>;

// Share a fixed prefix, retaining at most 2 MiB of slots. Beyond this
// limit use a sparse, request-local table and discard it after the call.
const CAPACITY: usize = 2 * 1024 * 1024 / size_of::<Metres>();

#[derive(Default, Clone)]
pub(crate) struct Lengths(Arc<OnceLock<Box<[Metres]>>>);

pub(super) struct Query<'a> {
    graph: &'a Network,
    layer: &'a TransitLayer,
    lengths: &'a Lengths,
    extra: HashMap<u32, Option<f64>>,
    meter: crate::fastmath_trig::Length,
}

impl Lengths {
    pub(super) fn query<'a>(&'a self, graph: &'a Network, layer: &'a TransitLayer) -> Query<'a> {
        Query {
            graph,
            layer,
            lengths: self,
            extra: HashMap::new(),
            meter: Default::default(),
        }
    }
}

impl Query<'_> {
    pub(super) fn metres(&mut self, p: u32) -> Option<f64> {
        let i = p as usize;
        let compute = || {
            crate::itinerary::stop_distances(self.graph.street(), self.layer, i, &mut self.meter)
                .and_then(|v| v.last().copied())
                .filter(|d| d.is_finite())
        };
        if i >= CAPACITY {
            return *self.extra.entry(p).or_insert_with(compute);
        }
        let slots = self.lengths.0.get_or_init(|| {
            let count = self.layer.patterns.len().min(CAPACITY);
            (0..count).map(|_| Metres::new()).collect()
        });
        *slots[i].get_or_init(compute)
    }
}
