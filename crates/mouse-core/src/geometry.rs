use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Vector geometry descriptor for a mouse silhouette, LED strips, wheel ribs, and button hitboxes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MouseShape {
    pub size: [f32; 2],
    pub body: Vec<[f32; 2]>,
    pub thumb: Vec<[f32; 2]>,
    pub strips: Vec<Vec<[f32; 2]>>,
    pub wheel_ribs: Vec<[[f32; 2]; 2]>,
    pub anchors: BTreeMap<String, [f32; 2]>,
    /// Named button polygons keyed by UI ID ("1".."8"), ignoring extra keys like "source".
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl MouseShape {
    pub fn from_json_str(raw: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(raw)
    }

    pub fn button_polygon(&self, ui_id: &str) -> Option<Vec<[f32; 2]>> {
        let val = self.extra.get(ui_id)?;
        serde_json::from_value(val.clone()).ok()
    }

    pub fn anchor(&self, ui_id: &str) -> Option<[f32; 2]> {
        self.anchors.get(ui_id).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_shape_with_flatten_buttons() {
        let raw = r#"{
            "size": [629.7, 1000.0],
            "body": [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
            "thumb": [[1.0, 1.0], [2.0, 2.0], [1.0, 2.0]],
            "strips": [[[0.0, 0.0], [1.0, 1.0], [2.0, 0.0]]],
            "wheel_ribs": [[[1.0, 1.0], [2.0, 1.0]]],
            "anchors": {"1": [5.0, 5.0]},
            "1": [[1.0, 1.0], [4.0, 1.0], [4.0, 4.0]]
        }"#;
        let shape = MouseShape::from_json_str(raw).unwrap();
        assert_eq!(shape.size, [629.7, 1000.0]);
        assert_eq!(shape.button_polygon("1").unwrap().len(), 3);
        assert_eq!(shape.anchor("1"), Some([5.0, 5.0]));
    }
}
