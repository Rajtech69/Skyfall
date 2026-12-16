//! Minimal JSON Schema (2020-12) validator for the Skyfall protocol schema.
//!
//! We deliberately don't pull a general-purpose validator crate: this one
//! supports exactly the keyword subset `skyfall-protocol.v1.json` uses, has
//! no heavyweight dependencies, and is itself tested against the real
//! schema file. The Python brain remains the authoritative validator
//! (`jsonschema` on the same file); this is the Rust side's contract check.
//!
//! Supported keywords: `$ref` (into `$defs`), `type`, `enum`, `const`,
//! `oneOf`, `allOf`, `if`/`then`, `required`, `properties`,
//! `additionalProperties`, `items`, `minItems`, `maxItems`, `uniqueItems`,
//! `minProperties`, `minLength`, `maxLength`, `pattern`, `minimum`, `maximum`.

use serde_json::Value;

/// A compiled protocol schema.
#[derive(Debug)]
pub struct Validator {
    root: Value,
}

impl Validator {
    /// Build from the checked-in schema JSON.
    pub fn from_json(schema_json: &str) -> Result<Self, String> {
        let root: Value =
            serde_json::from_str(schema_json).map_err(|e| format!("schema is not JSON: {e}"))?;
        Ok(Self { root })
    }

    /// Validate one instance; returns all violations, empty means valid.
    pub fn validate(&self, instance: &Value) -> Result<(), Vec<String>> {
        let mut errors = Vec::new();
        let mut path = Vec::new();
        self.eval(&self.root, instance, &mut path, &mut errors);
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    fn eval(&self, schema: &Value, instance: &Value, path: &mut Vec<String>, errors: &mut Vec<String>) {
        let Some(obj) = schema.as_object() else {
            // boolean schema: true accepts, false rejects
            if schema == &Value::Bool(false) {
                errors.push(format!("{}: rejected", Self::loc(path)));
            }
            return;
        };

        if let Some(reference) = obj.get("$ref").and_then(Value::as_str) {
            if let Some(target) = self.resolve(reference) {
                self.eval(target, instance, path, errors);
            } else {
                errors.push(format!("{}: unresolvable $ref {reference}", Self::loc(path)));
            }
            // In 2020-12 siblings of $ref also apply; our schema has only
            // description siblings, which are annotations.
            return;
        }

        if let Some(types) = obj.get("type") {
            if !Self::type_matches(types, instance) {
                errors.push(format!(
                    "{}: expected type {}, got {}",
                    Self::loc(path),
                    Self::describe_types(types),
                    Self::type_of(instance)
                ));
                return; // don't cascade type errors
            }
        }

        if let Some(en) = obj.get("enum").and_then(Value::as_array) {
            if !en.iter().any(|v| v == instance) {
                errors.push(format!("{}: {:?} is not one of the allowed values", Self::loc(path), instance));
            }
        }

        if let Some(c) = obj.get("const") {
            if c != instance {
                errors.push(format!("{}: expected const {c}, got {instance}", Self::loc(path)));
            }
        }

        if let Some(one_of) = obj.get("oneOf").and_then(Value::as_array) {
            let mut matched = 0;
            let mut first_errors: Option<Vec<String>> = None;
            for sub in one_of {
                let mut sub_errors = Vec::new();
                self.eval(sub, instance, &mut path.clone(), &mut sub_errors);
                if sub_errors.is_empty() {
                    matched += 1;
                } else if first_errors.is_none() {
                    first_errors = Some(sub_errors);
                }
            }
            if matched == 0 {
                let detail = first_errors.map(|e| format!(" (closest: {})", e.join("; "))).unwrap_or_default();
                errors.push(format!("{}: no oneOf variant matched{detail}", Self::loc(path)));
            } else if matched > 1 {
                errors.push(format!("{}: {matched} oneOf variants matched, expected exactly 1", Self::loc(path)));
            }
        }

        if let Some(all_of) = obj.get("allOf").and_then(Value::as_array) {
            for sub in all_of {
                self.eval(sub, instance, path, errors);
            }
        }

        if let Some(if_schema) = obj.get("if") {
            let mut probe = Vec::new();
            self.eval(if_schema, instance, &mut path.clone(), &mut probe);
            if probe.is_empty() {
                if let Some(then_schema) = obj.get("then") {
                    self.eval(then_schema, instance, path, errors);
                }
            }
        }

        if let Some(inst_obj) = instance.as_object() {
            if let Some(required) = obj.get("required").and_then(Value::as_array) {
                for key in required.iter().filter_map(Value::as_str) {
                    if !inst_obj.contains_key(key) {
                        errors.push(format!("{}: missing required property {key}", Self::loc(path)));
                    }
                }
            }
            let props = obj.get("properties").and_then(Value::as_object);
            if let Some(props) = props {
                for (key, sub) in props {
                    if let Some(value) = inst_obj.get(key) {
                        path.push(key.clone());
                        self.eval(sub, value, path, errors);
                        path.pop();
                    }
                }
            }
            if obj.get("additionalProperties") == Some(&Value::Bool(false)) {
                let declared: Vec<&String> = props.map(|p| p.keys().collect()).unwrap_or_default();
                for key in inst_obj.keys() {
                    if !declared.contains(&key) {
                        errors.push(format!("{}: additional property {key} is not allowed", Self::loc(path)));
                    }
                }
            }
            if let Some(min) = obj.get("minProperties").and_then(Value::as_u64) {
                if (inst_obj.len() as u64) < min {
                    errors.push(format!("{}: expected at least {min} properties", Self::loc(path)));
                }
            }
        }

        if let Some(inst_arr) = instance.as_array() {
            if let Some(items) = obj.get("items") {
                for (i, item) in inst_arr.iter().enumerate() {
                    path.push(i.to_string());
                    self.eval(items, item, path, errors);
                    path.pop();
                }
            }
            if let Some(min) = obj.get("minItems").and_then(Value::as_u64) {
                if (inst_arr.len() as u64) < min {
                    errors.push(format!("{}: expected at least {min} items", Self::loc(path)));
                }
            }
            if let Some(max) = obj.get("maxItems").and_then(Value::as_u64) {
                if inst_arr.len() as u64 > max {
                    errors.push(format!("{}: expected at most {max} items", Self::loc(path)));
                }
            }
            if obj.get("uniqueItems") == Some(&Value::Bool(true)) {
                for i in 0..inst_arr.len() {
                    for j in (i + 1)..inst_arr.len() {
                        if inst_arr[i] == inst_arr[j] {
                            errors.push(format!("{}: items {i} and {j} are duplicates", Self::loc(path)));
                        }
                    }
                }
            }
        }

        if let Some(s) = instance.as_str() {
            let len = s.chars().count() as u64;
            if let Some(min) = obj.get("minLength").and_then(Value::as_u64) {
                if len < min {
                    errors.push(format!("{}: string shorter than {min}", Self::loc(path)));
                }
            }
            if let Some(max) = obj.get("maxLength").and_then(Value::as_u64) {
                if len > max {
                    errors.push(format!("{}: string longer than {max}", Self::loc(path)));
                }
            }
            if let Some(pattern) = obj.get("pattern").and_then(Value::as_str) {
                match regex_lite::Regex::new(pattern) {
                    Ok(re) => {
                        if !re.is_match(s) {
                            errors.push(format!("{}: {s:?} does not match {pattern}", Self::loc(path)));
                        }
                    }
                    Err(e) => errors.push(format!("{}: invalid pattern in schema: {e}", Self::loc(path))),
                }
            }
        }

        if let Some(n) = instance.as_f64() {
            if let Some(min) = obj.get("minimum").and_then(Value::as_f64) {
                if n < min {
                    errors.push(format!("{}: {n} < minimum {min}", Self::loc(path)));
                }
            }
            if let Some(max) = obj.get("maximum").and_then(Value::as_f64) {
                if n > max {
                    errors.push(format!("{}: {n} > maximum {max}", Self::loc(path)));
                }
            }
        }
    }

    fn resolve(&self, reference: &str) -> Option<&Value> {
        let pointer = reference.strip_prefix('#')?;
        if pointer.is_empty() {
            return Some(&self.root);
        }
        self.root.pointer(pointer)
    }

    fn type_matches(types: &Value, instance: &Value) -> bool {
        match types {
            Value::String(t) => Self::one_type_matches(t, instance),
            Value::Array(ts) => ts.iter().filter_map(Value::as_str).any(|t| Self::one_type_matches(t, instance)),
            _ => true,
        }
    }

    fn one_type_matches(t: &str, instance: &Value) -> bool {
        match t {
            "object" => instance.is_object(),
            "array" => instance.is_array(),
            "string" => instance.is_string(),
            "number" => instance.is_number(),
            "integer" => instance.is_i64() || instance.is_u64() || instance.as_f64().map(|f| f.fract() == 0.0).unwrap_or(false),
            "boolean" => instance.is_boolean(),
            "null" => instance.is_null(),
            _ => false,
        }
    }

    fn describe_types(types: &Value) -> String {
        match types {
            Value::String(t) => t.clone(),
            Value::Array(ts) => ts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("|"),
            _ => "?".into(),
        }
    }

    fn type_of(instance: &Value) -> &'static str {
        match instance {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        }
    }

    fn loc(path: &[String]) -> String {
        if path.is_empty() {
            "<root>".to_string()
        } else {
            path.join(".")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn v() -> Validator {
        Validator::from_json(crate::SCHEMA_JSON).unwrap()
    }

    fn minimal_msg() -> Value {
        json!({
            "v": 1,
            "type": "status",
            "id": "a1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5d",
            "ts": "2026-12-17T00:00:00.000Z",
            "payload": { "state": "idle" }
        })
    }

    #[test]
    fn accepts_minimal_valid_message() {
        v().validate(&minimal_msg()).unwrap();
    }

    #[test]
    fn rejects_wrong_version() {
        let mut m = minimal_msg();
        m["v"] = json!(2);
        assert!(v().validate(&m).is_err());
    }

    #[test]
    fn rejects_unknown_type() {
        let mut m = minimal_msg();
        m["type"] = json!("bogus");
        assert!(v().validate(&m).is_err());
    }

    #[test]
    fn rejects_uppercase_uuid() {
        let mut m = minimal_msg();
        m["id"] = json!("A1B2C3D4-E5F6-4A7B-8C9D-0E1F2A3B4C5D");
        assert!(v().validate(&m).is_err());
    }

    #[test]
    fn rejects_missing_ts() {
        let mut m = minimal_msg();
        m.as_object_mut().unwrap().remove("ts");
        assert!(v().validate(&m).is_err());
    }

    #[test]
    fn rejects_extra_envelope_key() {
        let mut m = minimal_msg();
        m["surprise"] = json!(1);
        assert!(v().validate(&m).is_err());
    }

    #[test]
    fn rejects_extra_payload_key() {
        let mut m = minimal_msg();
        m["payload"]["surprise"] = json!(1);
        assert!(v().validate(&m).is_err());
    }

    #[test]
    fn rejects_wrong_payload_for_type() {
        // status payload on a stop message: the if/then must catch it
        let mut m = minimal_msg();
        m["type"] = json!("stop");
        assert!(v().validate(&m).is_err());
    }

    #[test]
    fn rejects_bad_status_state() {
        let mut m = minimal_msg();
        m["payload"]["state"] = json!("dancing");
        assert!(v().validate(&m).is_err());
    }

    #[test]
    fn rejects_negative_coordinate() {
        let m = json!({
            "v": 1,
            "type": "action_request",
            "id": "a1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5d",
            "ts": "2026-12-17T00:00:00.000Z",
            "payload": {
                "frame_id": "b1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5d",
                "action": { "kind": "click", "x": -5, "y": 1 },
                "explanation": "e",
                "safety": { "class": "safe", "category": "none", "rule_ids": [] }
            }
        });
        assert!(v().validate(&m).is_err());
    }

    #[test]
    fn reports_all_errors_not_just_first() {
        let mut m = minimal_msg();
        m["v"] = json!(2);
        m["type"] = json!("bogus");
        let errs = v().validate(&m).unwrap_err();
        assert!(errs.len() >= 2, "{errs:?}");
    }
}
