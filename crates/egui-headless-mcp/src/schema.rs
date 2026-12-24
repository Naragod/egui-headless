//! What a tool schema shows an agent, and the argument names it takes.

use crate::args::ArgError;

/// Refuses argument names the schema does not list, which parsing would drop in silence:
/// `{"buton": "secondary"}` would click the primary button.
pub fn check_names<'a>(
    tool: &str,
    given: impl Iterator<Item = &'a String>,
    schema: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), ArgError> {
    let known = schema.get("properties").and_then(|p| p.as_object());
    let takes = |name: &str| known.is_some_and(|p| p.contains_key(name));
    let unknown: Vec<&str> = given.map(String::as_str).filter(|n| !takes(n)).collect();
    if unknown.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = known
        .into_iter()
        .flatten()
        .map(|(k, _)| k.as_str())
        .collect();
    Err(ArgError(format!(
        "{tool} takes no {}; it takes {}",
        unknown.join(", "),
        names.join(", ")
    )))
}

/// Properties most tools share, described once in the server's instructions instead.
const SHARED: [&str; 8] = [
    "app", "ref", "x", "y", "region", "root", "observe", "max_ms",
];
/// Schema words an agent can do without: the server checks them, or a description says them.
const NOISE: [&str; 7] = [
    "$schema",
    "format",
    "default",
    "minimum",
    "minItems",
    "maxItems",
    "additionalProperties",
];

pub type Map = serde_json::Map<String, serde_json::Value>;

/// A tool schema cut to what an agent reads: `$defs` inlined, no `null` types, none of
/// [`NOISE`], and a [`SHARED`] property left as a bare name, so its schema can still refuse a
/// misspelt one. Agents read every tool's schema each session.
pub fn slim_schema(value: &mut serde_json::Value) {
    let serde_json::Value::Object(schema) = value else {
        return;
    };
    let defs = schema.remove("$defs");
    slim(schema, defs.as_ref().and_then(|d| d.as_object()));
}

fn slim(node: &mut Map, defs: Option<&Map>) {
    if let Some(serde_json::Value::String(path)) = node.remove("$ref") {
        let def = defs.and_then(|d| d.get(path.trim_start_matches("#/$defs/")));
        for (key, v) in def.and_then(|d| d.as_object()).into_iter().flatten() {
            node.entry(key.clone()).or_insert_with(|| v.clone());
        }
    }
    for key in NOISE {
        node.remove(key);
    }
    if let Some(serde_json::Value::Array(types)) = node.get_mut("type") {
        types.retain(|t| t != "null");
        if let [one] = types.as_slice() {
            let one = one.clone();
            node.insert("type".into(), one);
        }
    }
    if let Some(serde_json::Value::Object(props)) = node.get_mut("properties") {
        for (name, prop) in props.iter_mut() {
            let Some(prop) = prop.as_object_mut() else {
                continue;
            };
            match SHARED.contains(&name.as_str()) {
                true => prop.clear(),
                false => slim(prop, defs),
            }
        }
    }
    if let Some(items) = node.get_mut("items").and_then(|i| i.as_object_mut()) {
        slim(items, defs);
    }
    // A branch of a choice repeats what its property's own description says.
    let branches = node.get_mut("anyOf").and_then(|b| b.as_array_mut());
    for branch in branches
        .into_iter()
        .flatten()
        .filter_map(|b| b.as_object_mut())
    {
        branch.remove("description");
        slim(branch, defs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_slim_schema_drops_nulls_noise_and_shared_schemas() {
        let mut schema = json!({
            "$schema": "x",
            "$defs": {"FormatArg": {"enum": ["rows", "table"], "type": "string"}},
            "properties": {
                "app": {"default": null, "type": ["string", "null"], "description": "d"},
                "max_ms": {"default": null, "format": "uint64", "minimum": 0, "type": ["integer", "null"]},
                "dx": {"default": 0.0, "format": "float", "type": "number", "description": "d"},
                "format": {"$ref": "#/$defs/FormatArg", "description": "f"},
                "to": {"anyOf": [{"description": "a ref", "type": "string"},
                    {"items": {"type": "number"}, "maxItems": 2, "minItems": 2, "type": "array"}]},
                "steps": {"items": {"additionalProperties": true, "type": "object"}, "type": "array"}
            }
        });
        slim_schema(&mut schema);
        assert_eq!(
            schema,
            json!({"properties": {
                "app": {},
                "max_ms": {},
                "dx": {"type": "number", "description": "d"},
                "format": {"enum": ["rows", "table"], "type": "string", "description": "f"},
                "to": {"anyOf": [{"type": "string"}, {"items": {"type": "number"}, "type": "array"}]},
                "steps": {"items": {"type": "object"}, "type": "array"}
            }})
        );
    }

    #[test]
    fn unknown_argument_names_are_refused() {
        let schema = json!({"properties": {"ref": {}, "button": {}}});
        let schema = schema.as_object().expect("object");
        let names = |list: &[&str]| list.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert!(check_names("ui_click", names(&["ref", "button"]).iter(), schema).is_ok());
        let Err(ArgError(why)) = check_names("ui_click", names(&["ref", "buton"]).iter(), schema)
        else {
            panic!("should refuse")
        };
        assert_eq!(why, "ui_click takes no buton; it takes button, ref");
    }
}
