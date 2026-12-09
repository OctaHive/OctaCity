//! Codex Structured Outputs projection of an immutable Flow schema.
//!
//! Provider-only nullable optionals are converted back before the unchanged
//! domain validator runs. Raw retained records and Flow schema digests stay exact.
use crate::CodexCompilationError;
use octacity_protocol::{
  CHANGE_SET_COMMIT_RESULT_FIELD, CHANGE_SET_COMMIT_SUBJECT_FIELD, ChangeSetCommitStyleV3,
  MAX_CHANGE_SET_COMMIT_SUBJECT_CHARS,
};
use octacity_server_factory::FlowValueSchema;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const RESULT_VALUE: &str = "value";

pub(crate) fn flow_result_schema(shape: &FlowValueSchema) -> Result<Value, CodexCompilationError> {
  let schema = json_schema(shape)?;
  if !matches!(shape, FlowValueSchema::String { .. }) {
    return Ok(schema);
  }
  // Structured Outputs requires an object at the root. The Flow contract
  // and handoff still carry the declared value, without this wire envelope.
  Ok(json!({
    "type": "object",
    "properties": {(RESULT_VALUE): schema},
    "required": [RESULT_VALUE],
    "additionalProperties": false
  }))
}

pub(crate) fn capture_result_schema(result: Value) -> Value {
  json!({
    "type": "object",
    "properties": {
      (CHANGE_SET_COMMIT_RESULT_FIELD): result,
      (CHANGE_SET_COMMIT_SUBJECT_FIELD): {
        "description": format!("Write one lowercase Conventional Commits subject of at most {MAX_CHANGE_SET_COMMIT_SUBJECT_CHARS} characters describing what the final edits accomplish for the task. Choose the type and optional scope by meaning. Include no trailing period, private evidence, credentials, commit body, or attempt ID. Return null if there are no edits or you cannot provide a safe subject."),
        // The Agent validates this advisory text before authoring the commit.
        // A bad subject must not invalidate an otherwise valid task result.
        "anyOf": [{"type": "string"}, {"type": "null"}]
      }
    },
    "required": [CHANGE_SET_COMMIT_RESULT_FIELD, CHANGE_SET_COMMIT_SUBJECT_FIELD],
    "additionalProperties": false
  })
}

pub(crate) fn decode_flow_result(
  shape: &FlowValueSchema,
  mut value: Value,
  capture_style: Option<ChangeSetCommitStyleV3>,
) -> Option<Value> {
  if capture_style == Some(ChangeSetCommitStyleV3::ConventionalV2) {
    value = value.as_object_mut()?.remove(CHANGE_SET_COMMIT_RESULT_FIELD)?;
  }
  if matches!(shape, FlowValueSchema::String { .. }) {
    let envelope = value.as_object_mut()?;
    if envelope.len() != 1 {
      return None;
    }
    value = envelope.remove(RESULT_VALUE)?;
  }
  restore_optional_fields(shape, &mut value);
  Some(value)
}

pub(crate) fn json_schema(shape: &FlowValueSchema) -> Result<Value, CodexCompilationError> {
  Ok(match shape {
    FlowValueSchema::Reference { .. } => return Err(CodexCompilationError::NodeBindings),
    FlowValueSchema::Object { fields } => {
      let properties = fields
        .iter()
        .map(|(name, field)| {
          let schema = json_schema(field.value())?;
          // Native Structured Outputs requires every property to be present.
          // Null represents an absent optional field at this transport boundary.
          let schema = if field.is_required() {
            schema
          } else {
            json!({"anyOf":[schema, {"type":"null"}]})
          };
          Ok((name.as_str().to_owned(), schema))
        })
        .collect::<Result<BTreeMap<_, _>, CodexCompilationError>>()?;
      let required = fields.keys().map(|name| name.as_str()).collect::<Vec<_>>();
      json!({"type":"object", "properties":properties, "required":required, "additionalProperties":false})
    }
    // JSON Schema counts code points, whereas Flow counts UTF-8 bytes. Generate
    // a safe subset: reserve four bytes per character and at least min_bytes
    // characters. Tight byte intervals remain satisfiable using ASCII. This
    // narrows model generation only; retained Flow schemas/validation stay exact.
    FlowValueSchema::String { min_bytes, max_bytes } => {
      let unicode_maximum = max_bytes / 4;
      let ascii_only = *min_bytes > unicode_maximum || (*max_bytes > 0 && unicode_maximum == 0);
      let maximum_characters = if ascii_only { *max_bytes } else { unicode_maximum };
      let mut schema = json!({
        "type":"string", "minLength":min_bytes,
        "maxLength":maximum_characters,
        "description":format!("The decoded string must contain {min_bytes} to {max_bytes} UTF-8 bytes (not characters). Generation allows at most {maximum_characters} Unicode characters. Rewrite concisely to preserve the requested facts in complete words and sentences; never clip a longer answer.")
      });
      if ascii_only {
        schema["pattern"] = json!(r"^[\u0000-\u007f]*$");
      }
      schema
    }
    FlowValueSchema::Integer { minimum, maximum } => json!({"type":"integer", "minimum":minimum, "maximum":maximum}),
    FlowValueSchema::Boolean => json!({"type":"boolean"}),
    FlowValueSchema::Array {
      item,
      min_items,
      max_items,
    } => json!({"type":"array", "items":json_schema(item)?, "minItems":min_items, "maxItems":max_items}),
    FlowValueSchema::Enum { values } => json!({"enum":values}),
    FlowValueSchema::ExternallyTagged { variants } => {
      let alternatives = variants.iter().map(|(name, shape)| {
        Ok(match shape {
          None => json!({"type":"string", "const":name}),
          Some(shape) => json!({"type":"object", "properties":{name:json_schema(shape)?}, "required":[name], "additionalProperties":false}),
        })
      }).collect::<Result<Vec<_>, CodexCompilationError>>()?;
      json!({"oneOf":alternatives})
    }
  })
}

/// Restores absent optional fields without accepting unknown fields, altering
/// required values, or discarding null explicitly declared by a finite enum.
pub(crate) fn restore_optional_fields(shape: &FlowValueSchema, value: &mut Value) {
  match (shape, value) {
    (FlowValueSchema::Object { fields }, Value::Object(object)) => {
      for (name, field) in fields {
        let nullable = matches!(field.value(), FlowValueSchema::Enum { values } if values.contains(&Value::Null));
        if !field.is_required() && !nullable && object.get(name.as_str()).is_some_and(Value::is_null) {
          object.remove(name.as_str());
        } else if let Some(value) = object.get_mut(name.as_str()) {
          restore_optional_fields(field.value(), value);
        }
      }
    }
    (FlowValueSchema::Array { item, .. }, Value::Array(values)) => {
      for value in values {
        restore_optional_fields(item, value);
      }
    }
    (FlowValueSchema::ExternallyTagged { variants }, Value::Object(object)) => {
      for (name, value) in object {
        if let Some(Some(shape)) = variants.get(name) {
          restore_optional_fields(shape, value);
        }
      }
    }
    _ => {}
  }
}
