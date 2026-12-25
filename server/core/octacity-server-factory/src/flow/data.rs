use crate::{FactoryDigest, FactoryError, FactoryKey, ImmutableReference};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Hard retained payload byte ceiling, including schema metadata.
pub const MAX_FLOW_DATA_BYTES: usize = 1_048_576;
/// Hard encoded configured schema ceiling.
pub const MAX_FLOW_SCHEMA_BYTES: usize = 64 * 1024;
/// Hard configured shape nesting ceiling.
pub const MAX_FLOW_SCHEMA_DEPTH: usize = 16;
/// Hard number of fields or finite enum alternatives at one shape node.
pub const MAX_FLOW_SCHEMA_ENTRIES: usize = 64;
/// Hard number of immutable data contracts in a Flow's catalogue.
/// A multi-step Flow can compose more contracts than one object can have fields.
pub const MAX_FLOW_DATA_SCHEMAS: usize = 256;
/// Hard configured array-length ceiling.
pub const MAX_FLOW_SCHEMA_ITEMS: u16 = 128;

/// Field carrying bounded PR findings in a compatible Delivery Coder input.
pub const PR_REWORK_CODER_FEEDBACK: &str = "pr_remediation";

/// Configured shape of a node value; field names carry no runtime stage semantics.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "type", deny_unknown_fields)]
pub enum FlowValueSchema {
  /// Named editable-template shape, expanded before immutable publication.
  /// An unresolved reference is never a valid published data contract.
  Reference {
    /// Exact choice in the same template catalogue.
    schema: FactoryKey,
  },
  /// Closed object: every undeclared field is rejected.
  Object {
    /// Declared field shapes and presence requirements.
    fields: BTreeMap<FactoryKey, FlowFieldSchema>,
  },
  /// Bounded UTF-8 text.
  String {
    /// Inclusive lower byte bound.
    min_bytes: usize,
    /// Inclusive upper byte bound.
    max_bytes: usize,
  },
  /// Exact signed integer within configured bounds.
  Integer {
    /// Inclusive lower bound.
    #[serde(deserialize_with = "deserialize_integer_bound")]
    minimum: i64,
    /// Inclusive upper bound.
    #[serde(deserialize_with = "deserialize_integer_bound")]
    maximum: i64,
  },
  /// Boolean observation; schema validation does not grant acceptance.
  Boolean,
  /// Bounded ordered sequence of values sharing one configured shape.
  Array {
    /// Shape of every item.
    item: Box<FlowValueSchema>,
    /// Inclusive lower length bound.
    min_items: u16,
    /// Inclusive upper length bound.
    max_items: u16,
  },
  /// Non-empty finite set of scalar values, including explicit null when declared.
  Enum {
    /// Exact allowed values; object/array alternatives are rejected.
    values: Vec<Value>,
  },
  /// Finite externally tagged alternatives, preserving existing typed JSON wires.
  ExternallyTagged {
    /// A null shape declares a unit string; a shape declares a single-key object.
    /// Variant names are bounded data tags, independent of graph identifiers.
    variants: BTreeMap<String, Option<Box<FlowValueSchema>>>,
  },
}

/// Management clients may carry an exact decimal bound through JSON. Storage
/// serialization remains numeric, preserving all existing canonical digests.
fn deserialize_integer_bound<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
  #[derive(Deserialize)]
  #[serde(untagged)]
  enum Bound {
    Integer(i64),
    Decimal(String),
  }
  match Bound::deserialize(deserializer)? {
    Bound::Integer(value) => Ok(value),
    Bound::Decimal(text) => {
      let value = text
        .parse::<i64>()
        .map_err(|_| serde::de::Error::custom("invalid signed integer bound"))?;
      if value.to_string() != text {
        return Err(serde::de::Error::custom("noncanonical signed integer bound"));
      }
      Ok(value)
    }
  }
}

/// Maximum UTF-8 bytes in one externally tagged data variant name.
pub const MAX_FLOW_VARIANT_NAME_BYTES: usize = 128;

/// Presence and shape of one configured object field.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FlowFieldSchema {
  required: bool,
  value: FlowValueSchema,
}
impl FlowFieldSchema {
  /// Returns whether this field must be present.
  #[must_use]
  pub const fn is_required(&self) -> bool {
    self.required
  }
  /// Returns the configured value shape.
  #[must_use]
  pub const fn value(&self) -> &FlowValueSchema {
    &self.value
  }
  /// Declares a field that must be present.
  #[must_use]
  pub const fn required(value: FlowValueSchema) -> Self {
    Self { required: true, value }
  }
  /// Declares a field that may be absent, but is validated when supplied.
  #[must_use]
  pub const fn optional(value: FlowValueSchema) -> Self {
    Self { required: false, value }
  }
}

/// Immutable configured data contract shared by all logical nodes.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "DataSchemaWire")]
pub struct FlowDataSchema {
  reference: ImmutableReference,
  shape: FlowValueSchema,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DataSchemaWire {
  reference: ImmutableReference,
  shape: FlowValueSchema,
}
impl TryFrom<DataSchemaWire> for FlowDataSchema {
  type Error = FactoryError;
  fn try_from(wire: DataSchemaWire) -> Result<Self, Self::Error> {
    let schema = Self::new(
      wire.reference.identity().clone(),
      wire.reference.version().clone(),
      wire.shape,
    )?;
    if schema.reference != wire.reference {
      return Err(invalid());
    }
    Ok(schema)
  }
}
impl FlowDataSchema {
  /// Recognizes the Coder role across compatible versions of the closed input schema.
  pub fn is_pr_rework_coder_input(&self) -> bool {
    self.reference().identity().as_str() == "factory.base.implementation_input"
      && matches!(self.shape(), FlowValueSchema::Object { fields } if fields.iter().any(|(key, field)|
        key.as_str() == PR_REWORK_CODER_FEEDBACK
          && matches!(field.value(), FlowValueSchema::Array { item, .. } if matches!(item.as_ref(), FlowValueSchema::String { .. }))))
  }

  /// Content-addresses the complete configured shape under an operator-owned name/version.
  pub fn new(identity: FactoryKey, version: FactoryKey, shape: FlowValueSchema) -> Result<Self, FactoryError> {
    shape.validate(0)?;
    let bytes = serde_json::to_vec(&(&identity, &version, &shape)).map_err(|_| invalid())?;
    if bytes.len() > MAX_FLOW_SCHEMA_BYTES {
      return Err(invalid());
    }
    let reference = ImmutableReference::new(
      identity,
      version,
      FactoryDigest::sha256("octacity.factory.flow-data-schema.v1", &[&bytes]),
    );
    Ok(Self { reference, shape })
  }
  /// Proves that every value allowed by a producer shape fits this configured schema.
  /// Invalid/unresolved producer shapes fail closed; finite alternatives are checked
  /// individually, while objects and ranges are compared structurally.
  #[must_use]
  pub fn accepts_all(&self, producer: &FlowValueSchema) -> bool {
    self.shape.accepts_all(producer)
  }
  /// Returns the validated shape for trusted capability compilers.
  #[must_use]
  pub const fn shape(&self) -> &FlowValueSchema {
    &self.shape
  }
  /// Returns the exact contract name, version and content identity.
  #[must_use]
  pub const fn reference(&self) -> &ImmutableReference {
    &self.reference
  }
}

/// Schema-validated observations; this value cannot assert trusted acceptance.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FlowPayload {
  schema: ImmutableReference,
  value: Value,
}
impl FlowPayload {
  /// Validates observations using the exact configured contract before use.
  pub fn new(schema: &FlowDataSchema, value: Value) -> Result<Self, FactoryError> {
    if !schema.shape.accepts(&value) {
      return Err(invalid());
    }
    let payload = Self {
      schema: schema.reference.clone(),
      value,
    };
    if serde_json::to_vec(&payload).map_err(|_| invalid())?.len() > MAX_FLOW_DATA_BYTES {
      return Err(invalid());
    }
    Ok(payload)
  }
  /// Restores bounded bytes using an exact trusted schema, without accepting a replacement.
  pub fn restore(bytes: &[u8], schema: &FlowDataSchema) -> Result<Self, FactoryError> {
    if bytes.len() > MAX_FLOW_DATA_BYTES {
      return Err(invalid());
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Wire {
      schema: ImmutableReference,
      value: Value,
    }
    let wire: Wire = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if &wire.schema != schema.reference() {
      return Err(invalid());
    }
    Self::new(schema, wire.value)
  }
  /// Returns the exact schema consumed by validation.
  #[must_use]
  pub const fn schema(&self) -> &ImmutableReference {
    &self.schema
  }
  /// Returns observations, without lifecycle or evidence authority.
  #[must_use]
  pub const fn value(&self) -> &Value {
    &self.value
  }
}
impl FlowValueSchema {
  /// Checks an observed canonical value against this complete bounded shape.
  #[must_use]
  pub fn accepts_value(&self, value: &Value) -> bool {
    self.validate(0).is_ok() && self.accepts(value)
  }
  /// Proves structural compatibility without constructing a synthetic named publication.
  /// Invalid or unresolved shapes fail closed on either side.
  #[must_use]
  pub fn accepts_all(&self, producer: &Self) -> bool {
    self.validate(0).is_ok() && producer.validate(0).is_ok() && self.covers(producer)
  }
  /// Whether the pointer is present in every value allowed by this shape.
  pub(super) fn guarantees_pointer(&self, path: &str) -> bool {
    if path.is_empty() {
      return true;
    }
    let Some((key, tail)) = super::mapping::projection_segment(path) else {
      return false;
    };
    match self {
      Self::Object { fields } => fields
        .iter()
        .find(|(name, _)| name.as_str() == key)
        .is_some_and(|(_, field)| field.is_required() && field.value().guarantees_pointer(tail)),
      Self::Array { item, min_items, .. } => key
        .parse::<u16>()
        .is_ok_and(|index| index < *min_items && index.to_string() == key && item.guarantees_pointer(tail)),
      Self::ExternallyTagged { variants } if variants.len() == 1 => variants
        .get(&key)
        .and_then(Option::as_ref)
        .is_some_and(|shape| shape.guarantees_pointer(tail)),
      _ => false,
    }
  }

  pub(super) fn resolve(
    &self,
    schemas: &BTreeMap<FactoryKey, crate::FlowTemplateSchema>,
    depth: usize,
    remaining: &mut usize,
  ) -> Result<Self, FactoryError> {
    *remaining = remaining.checked_sub(1).ok_or_else(invalid)?;
    if depth > MAX_FLOW_SCHEMA_DEPTH {
      return Err(invalid());
    }
    Ok(match self {
      Self::Reference { schema } => {
        schemas
          .get(schema)
          .ok_or_else(invalid)?
          .shape
          .resolve(schemas, depth + 1, remaining)?
      }
      Self::Object { fields } => Self::Object {
        fields: fields
          .iter()
          .map(|(key, field)| {
            Ok((
              key.clone(),
              FlowFieldSchema {
                required: field.required,
                value: field.value.resolve(schemas, depth + 1, remaining)?,
              },
            ))
          })
          .collect::<Result<_, FactoryError>>()?,
      },
      Self::Array {
        item,
        min_items,
        max_items,
      } => Self::Array {
        item: Box::new(item.resolve(schemas, depth + 1, remaining)?),
        min_items: *min_items,
        max_items: *max_items,
      },
      Self::ExternallyTagged { variants } => Self::ExternallyTagged {
        variants: variants
          .iter()
          .map(|(name, shape)| {
            Ok((
              name.clone(),
              shape
                .as_ref()
                .map(|shape| shape.resolve(schemas, depth + 1, remaining).map(Box::new))
                .transpose()?,
            ))
          })
          .collect::<Result<_, FactoryError>>()?,
      },
      other => other.clone(),
    })
  }
  fn validate(&self, depth: usize) -> Result<(), FactoryError> {
    if depth > MAX_FLOW_SCHEMA_DEPTH {
      return Err(invalid());
    }
    match self {
      Self::Boolean => (),
      Self::Integer { minimum, maximum } if minimum <= maximum => (),
      Self::String { min_bytes, max_bytes } if min_bytes <= max_bytes && *max_bytes <= MAX_FLOW_DATA_BYTES => (),
      Self::Array {
        item,
        min_items,
        max_items,
      } if min_items <= max_items && *max_items <= MAX_FLOW_SCHEMA_ITEMS => item.validate(depth + 1)?,
      Self::Object { fields } if fields.len() <= MAX_FLOW_SCHEMA_ENTRIES => {
        for field in fields.values() {
          field.value.validate(depth + 1)?;
        }
      }
      Self::Enum { values } if !values.is_empty() && values.len() <= MAX_FLOW_SCHEMA_ENTRIES => {
        if values
          .iter()
          .enumerate()
          .any(|(index, value)| value.is_object() || value.is_array() || values[..index].contains(value))
        {
          return Err(invalid());
        }
      }
      Self::ExternallyTagged { variants } if !variants.is_empty() && variants.len() <= MAX_FLOW_SCHEMA_ENTRIES => {
        for (name, shape) in variants {
          if name.trim().is_empty() || name.len() > MAX_FLOW_VARIANT_NAME_BYTES || name.chars().any(char::is_control) {
            return Err(invalid());
          }
          if let Some(shape) = shape {
            shape.validate(depth + 1)?;
          }
        }
      }
      _ => return Err(invalid()),
    }
    Ok(())
  }
  pub(super) fn covers(&self, producer: &Self) -> bool {
    if let Self::Enum { values } = producer {
      return values.iter().all(|value| self.accepts(value));
    }
    match (self, producer) {
      (
        Self::String {
          min_bytes: a,
          max_bytes: b,
        },
        Self::String {
          min_bytes: c,
          max_bytes: d,
        },
      ) => a <= c && b >= d,
      (Self::Integer { minimum: a, maximum: b }, Self::Integer { minimum: c, maximum: d }) => a <= c && b >= d,
      (Self::Boolean, Self::Boolean) => true,
      (
        Self::Array {
          item: a,
          min_items: b,
          max_items: c,
        },
        Self::Array {
          item: d,
          min_items: e,
          max_items: f,
        },
      ) => b <= e && c >= f && a.covers(d),
      (Self::Object { fields: target }, Self::Object { fields: source }) => {
        source.iter().all(|(key, field)| {
          target
            .get(key)
            .is_some_and(|expected| expected.value.covers(&field.value))
        }) && target
          .iter()
          .all(|(key, field)| !field.required || source.get(key).is_some_and(|actual| actual.required))
      }
      (Self::ExternallyTagged { variants: target }, Self::ExternallyTagged { variants: source }) => {
        source.iter().all(|(name, shape)| {
          target.get(name).is_some_and(|expected| match (expected, shape) {
            (None, None) => true,
            (Some(expected), Some(actual)) => expected.covers(actual),
            _ => false,
          })
        })
      }
      _ => false,
    }
  }
  pub(super) fn accepts(&self, value: &Value) -> bool {
    match self {
      Self::Reference { .. } => false,
      Self::Boolean => value.is_boolean(),
      Self::Integer { minimum, maximum } => value.as_i64().is_some_and(|n| n >= *minimum && n <= *maximum),
      Self::String { min_bytes, max_bytes } => value
        .as_str()
        .is_some_and(|s| s.len() >= *min_bytes && s.len() <= *max_bytes),
      Self::Array {
        item,
        min_items,
        max_items,
      } => value.as_array().is_some_and(|values| {
        values.len() >= usize::from(*min_items)
          && values.len() <= usize::from(*max_items)
          && values.iter().all(|value| item.accepts(value))
      }),
      Self::Enum { values } => values.contains(value),
      Self::ExternallyTagged { variants } => match value {
        Value::String(name) => variants.get(name).is_some_and(Option::is_none),
        Value::Object(fields) if fields.len() == 1 => fields.iter().all(|(name, value)| {
          variants
            .get(name)
            .and_then(Option::as_ref)
            .is_some_and(|shape| shape.accepts(value))
        }),
        _ => false,
      },
      Self::Object { fields } => value.as_object().is_some_and(|object| {
        object.keys().all(|name| fields.keys().any(|key| key.as_str() == name))
          && fields.iter().all(|(key, field)| {
            object
              .get(key.as_str())
              .map_or(!field.required, |value| field.value.accepts(value))
          })
      }),
    }
  }
}
fn invalid() -> FactoryError {
  FactoryError::InvalidConfiguration {
    field: "Flow data contract",
  }
}
