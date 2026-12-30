//! Vertex labels and queues for walking and cycling. Street rows,
//! transit access, transfers and egress share the expansion rules.

#[cfg(test)]
mod access_tests;
mod frontier;
mod labels;
mod pending;

pub(crate) use frontier::{AccessLimits, Frontier, PointAccess, CHECK_INTERVAL};
pub(crate) use labels::{Labels, Pages};
