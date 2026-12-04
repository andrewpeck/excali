//! Serde model of the `.excalidraw` JSON format.
//!
//! Only the fields needed for rendering are modelled. Everything is optional
//! or defaulted so files from older/newer Excalidraw versions still load.

use std::collections::HashMap;

use serde::{Deserialize, Deserializer};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Scene {
    pub elements: Vec<Element>,
    pub app_state: AppState,
    pub files: HashMap<String, BinaryFile>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppState {
    #[serde(deserialize_with = "nullable")]
    pub view_background_color: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BinaryFile {
    #[serde(rename = "dataURL")]
    pub data_url: String,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Roundness {
    #[serde(rename = "type")]
    pub kind: u8,
    pub value: Option<f64>,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Crop {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub natural_width: f64,
    pub natural_height: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Element {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub is_deleted: bool,

    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub angle: f64,

    pub stroke_color: String,
    pub background_color: String,
    pub fill_style: String,
    pub stroke_width: f64,
    pub stroke_style: String,
    pub roughness: f64,
    pub opacity: f64,
    pub seed: f64,
    #[serde(deserialize_with = "nullable")]
    pub roundness: Option<Roundness>,
    #[serde(deserialize_with = "nullable")]
    pub frame_id: Option<String>,

    // text
    pub text: String,
    pub font_size: f64,
    pub font_family: f64,
    pub text_align: String,
    #[serde(deserialize_with = "nullable")]
    pub line_height: Option<f64>,
    #[serde(deserialize_with = "nullable")]
    pub container_id: Option<String>,

    // linear / freedraw
    pub points: Vec<[f64; 2]>,
    #[serde(deserialize_with = "nullable")]
    pub start_arrowhead: Option<String>,
    #[serde(deserialize_with = "nullable")]
    pub end_arrowhead: Option<String>,
    pub elbowed: bool,
    pub pressures: Vec<f64>,
    pub simulate_pressure: bool,

    // image
    #[serde(deserialize_with = "nullable")]
    pub file_id: Option<String>,
    #[serde(deserialize_with = "nullable")]
    pub scale: Option<[f64; 2]>,
    #[serde(deserialize_with = "nullable")]
    pub crop: Option<Crop>,

    // frame
    #[serde(deserialize_with = "nullable")]
    pub name: Option<String>,
}

impl Default for Element {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: String::new(),
            is_deleted: false,
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
            angle: 0.0,
            stroke_color: "#1e1e1e".into(),
            background_color: "transparent".into(),
            fill_style: "hachure".into(),
            stroke_width: 1.0,
            stroke_style: "solid".into(),
            roughness: 1.0,
            opacity: 100.0,
            seed: 1.0,
            roundness: None,
            frame_id: None,
            text: String::new(),
            font_size: 20.0,
            font_family: 1.0,
            text_align: "left".into(),
            line_height: None,
            container_id: None,
            points: Vec::new(),
            start_arrowhead: None,
            end_arrowhead: None,
            elbowed: false,
            pressures: Vec::new(),
            simulate_pressure: true,
            file_id: None,
            scale: None,
            crop: None,
            name: None,
        }
    }
}

/// Treats an explicit JSON `null` the same as a missing field.
fn nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

pub fn parse(json: &str) -> serde_json::Result<Scene> {
    serde_json::from_str(json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_use_defaults() {
        let scene = parse(r#"{"elements":[{"type":"rectangle"}]}"#).unwrap();
        let el = &scene.elements[0];
        assert_eq!(el.kind, "rectangle");
        assert_eq!(el.stroke_color, "#1e1e1e");
        assert_eq!(el.background_color, "transparent");
        assert_eq!(el.opacity, 100.0);
        assert_eq!(el.roughness, 1.0);
        assert!(!el.is_deleted);
        assert!(scene.files.is_empty());
        assert!(scene.app_state.view_background_color.is_none());
    }

    #[test]
    fn nulls_are_accepted() {
        let scene = parse(
            r#"{"appState":{"viewBackgroundColor":null},"elements":[{"type":"arrow",
                "roundness":null,"frameId":null,"startArrowhead":null,"endArrowhead":"arrow",
                "lineHeight":null,"containerId":null,"fileId":null,"scale":null,"crop":null}]}"#,
        )
        .unwrap();
        let el = &scene.elements[0];
        assert!(el.roundness.is_none() && el.frame_id.is_none() && el.start_arrowhead.is_none());
        assert_eq!(el.end_arrowhead.as_deref(), Some("arrow"));
    }

    #[test]
    fn real_world_fields_parse() {
        let scene = parse(
            r##"{"type":"excalidraw","version":2,"unknownField":1,
                "appState":{"viewBackgroundColor":"#fff","gridSize":null},
                "files":{"f1":{"mimeType":"image/png","dataURL":"data:image/png;base64,AAAA"}},
                "elements":[{"type":"line","seed":123.0,"roundness":{"type":2},
                    "points":[[0,0],[10.5,20]],"boundElements":[{"type":"text","id":"t"}]}]}"##,
        )
        .unwrap();
        let el = &scene.elements[0];
        assert_eq!(el.seed, 123.0);
        assert_eq!(el.roundness.unwrap().kind, 2);
        assert_eq!(el.points, vec![[0.0, 0.0], [10.5, 20.0]]);
        assert_eq!(scene.files["f1"].data_url, "data:image/png;base64,AAAA");
    }

    #[test]
    fn missing_elements_is_an_empty_scene() {
        assert!(parse("{}").unwrap().elements.is_empty());
    }

    #[test]
    fn invalid_json_is_an_error() {
        assert!(parse("not json").is_err());
        assert!(parse(r#"{"elements":{}}"#).is_err());
    }
}
