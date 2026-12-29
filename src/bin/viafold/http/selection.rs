//! HTTP routing identifiers are opaque. Resolve them before reading a body.
//! The selected service owns all operator paths.
use super::{
    Graph,
    admission::Group,
    graphs::{self, Directory, Failure, Key, Lease},
    json,
};
use axum::{
    http::{HeaderMap, StatusCode},
    response::Response,
};
use std::sync::Arc;
use viafold::Engine;

const HEADER: &str = "viafold-graph";

pub(super) enum Networks {
    Single(Arc<Graph>),
    Multiple(Arc<Directory>),
}

pub(super) enum Selection {
    Single(Arc<Graph>),
    Named(Arc<Directory>, Key),
}

pub(super) enum View {
    Single(Arc<Engine>),
    Named(Lease),
}

impl View {
    pub(super) fn engine(&self) -> &Engine {
        match self {
            Self::Single(engine) => engine,
            Self::Named(lease) => lease.engine(),
        }
    }
}

pub(super) enum Rejection {
    Invalid,
    Unknown,
}

impl Rejection {
    pub(super) fn response(self) -> Response {
        match self {
            Self::Invalid => json(
                StatusCode::BAD_REQUEST,
                r#"{"error":"invalid graph selection"}"#,
            ),
            Self::Unknown => json(StatusCode::NOT_FOUND, r#"{"error":"unknown graph"}"#),
        }
    }
}

impl Networks {
    pub(super) fn select(&self, headers: &HeaderMap) -> Result<Selection, Rejection> {
        let mut values = headers.get_all(HEADER).iter();
        let value = values.next();
        if values.next().is_some() {
            return Err(Rejection::Invalid);
        }
        match (self, value) {
            (Self::Single(graph), None) => Ok(Selection::Single(graph.clone())),
            (Self::Multiple(graphs), Some(raw)) => {
                let id = raw
                    .to_str()
                    .ok()
                    .filter(|id| graphs::valid_id(id))
                    .ok_or(Rejection::Invalid)?;
                let key = graphs.key(id).ok_or(Rejection::Unknown)?;
                Ok(Selection::Named(graphs.clone(), key))
            }
            _ => Err(Rejection::Invalid),
        }
    }

    pub(super) fn ready(&self, headers: &HeaderMap) -> Result<bool, Rejection> {
        // Without an ID this checks only that a valid directory is installed.
        if matches!(self, Self::Multiple(_)) && !headers.contains_key(HEADER) {
            return Ok(true);
        }
        Ok(match self.select(headers)? {
            Selection::Single(graph) => graph.ready(),
            Selection::Named(directory, key) => directory.ready(key),
        })
    }
}

impl Selection {
    pub(super) fn group(&self) -> Option<&Group> {
        match self {
            Self::Single(_) => None,
            Self::Named(directory, key) => directory.group(*key),
        }
    }

    pub(super) fn read(&self, closed: impl Fn() -> bool) -> Result<View, Failure> {
        match self {
            Self::Single(graph) => graph
                .read()
                .map(View::Single)
                .map_err(|_| Failure::Unavailable),
            Self::Named(directory, key) => directory.read(*key, closed).map(View::Named),
        }
    }
}
