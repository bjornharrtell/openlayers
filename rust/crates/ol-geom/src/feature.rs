use crate::Geometry;
use serde_json::{Map, Value};

/// Feature id, as in GeoJSON.
#[derive(Clone, Debug, PartialEq)]
pub enum Id {
    String(String),
    Number(f64),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Feature {
    pub id: Option<Id>,
    pub geometry: Option<Geometry>,
    pub properties: Map<String, Value>,
}

impl Feature {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with_geometry(geometry: Geometry) -> Self {
        Self {
            geometry: Some(geometry),
            ..Default::default()
        }
    }
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.properties.get(key)
    }
    pub fn set(&mut self, key: &str, v: Value) {
        self.properties.insert(key.to_string(), v);
    }
}
