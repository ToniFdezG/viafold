//! Row dictionaries from an independent implementation. See tests/reference/README.md.
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rows<T> {
    cases: BTreeMap<String, Vec<usize>>,
    rows: Vec<T>,
}

impl<T> Rows<T> {
    pub fn case(&self, name: &str) -> impl Iterator<Item = &T> {
        self.cases[name].iter().map(|&id| &self.rows[id])
    }
}

impl<T: Copy> Rows<Vec<T>> {
    pub fn cells(&self, name: &str) -> Vec<T> {
        self.case(name).flatten().copied().collect()
    }
}
