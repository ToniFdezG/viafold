//! Exact walking labels, queues and edge expansion shared by street
//! rows, transit access, transfers and egress.

#[cfg(test)]
mod access_tests;
mod frontier;
mod labels;
mod pending;

pub(crate) use frontier::{AccessLimits, Frontier, PointAccess, CHECK_INTERVAL};
pub(crate) use labels::{Labels, Pages};
