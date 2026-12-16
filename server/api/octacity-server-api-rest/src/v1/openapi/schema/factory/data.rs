use super::*;

pub(super) fn insert(schemas: &mut Map<String, Value>) {
  let bounds = octacity_server_application::factory_configuration_document_bounds();
  schemas.insert("FactoryIntegerBound".to_owned(), json!({"description":"Exact signed 64-bit schema bound. Responses use canonical decimal strings outside the JavaScript exact integer range; legacy JSON integers remain accepted.",
    "oneOf":[integer(),{"type":"string","minLength":1,"maxLength":20,"pattern":"^(0|-?[1-9][0-9]*)$"}]}));
  schemas.insert(
    "FactoryFlowDataSchema".to_owned(),
    object(
      [
        ("reference", schema_ref("FactoryImmutableReferenceResource")),
        ("shape", schema_ref("FactoryFlowValueSchema")),
      ],
      &["reference", "shape"],
    ),
  );
  schemas.insert(
    "FactoryFlowFieldSchema".to_owned(),
    object(
      [("required", boolean()), ("value", schema_ref("FactoryFlowValueSchema"))],
      &["required", "value"],
    ),
  );
  schemas.insert("FactoryFlowValueSchema".to_owned(),json!({"x-max-depth":bounds.schema_depth,"oneOf":[
    tagged("type","boolean",[],&[]),
    tagged("type","string",[("min_bytes",non_negative_integer()),("max_bytes",bounded_integer(0,bounds.value_bytes as u64))],&["min_bytes","max_bytes"]),
    tagged("type","integer",[("minimum",schema_ref("FactoryIntegerBound")),("maximum",schema_ref("FactoryIntegerBound"))],&["minimum","maximum"]),
    tagged("type","object",[("fields",bounded_map(schema_ref("FactoryFlowFieldSchema"),bounds.schema_entries))],&["fields"]),
    tagged("type","array",[("item",schema_ref("FactoryFlowValueSchema")),("min_items",non_negative_integer()),("max_items",bounded_integer(0,bounds.schema_items.into()))],&["item","min_items","max_items"]),
    tagged("type","enum",[("values",bounded_array(json!({"type":["string","integer","boolean","null"]}),bounds.schema_entries))],&["values"]),
    tagged("type","externally_tagged",[("variants",json!({
      "type":"object","minProperties":1,"maxProperties":bounds.schema_entries,
      "propertyNames":{"type":"string","minLength":1,"maxLength":bounds.schema_variant_name_bytes,"x-max-utf8-bytes":bounds.schema_variant_name_bytes},
      "additionalProperties":{"oneOf":[{"type":"null"},schema_ref("FactoryFlowValueSchema")]}
    }))],&["variants"]),
  ]}));
  schemas.insert(
    "FactoryFlowDataMapping".to_owned(),
    object([("value", schema_ref("FactoryFlowValueMapping"))], &["value"]),
  );
  let pointer = || schema_ref("FactoryFlowPointer");
  schemas.insert("FactoryFlowValueMapping".to_owned(),json!({"x-max-depth":bounds.schema_depth,"oneOf":[
    tagged("mapping","pointer",[("path",pointer())],&["path"]),
    tagged("mapping","constant",[("value",json!({}))],&["value"]),
    tagged("mapping","object",[("fields",bounded_map(schema_ref("FactoryFlowValueMapping"),bounds.schema_entries))],&["fields"]),
    tagged("mapping","array",[("items",bounded_array(schema_ref("FactoryFlowValueMapping"),bounds.schema_items.into()))],&["items"]),
    tagged("mapping","if_present",[("path",pointer()),("then",schema_ref("FactoryFlowValueMapping")),("otherwise",schema_ref("FactoryFlowValueMapping"))],&["path","then","otherwise"]),
  ]}));
  schemas.insert(
    "FactoryFlowPointer".to_owned(),
    json!({
      "type":"string", "maxLength":bounds.pointer_bytes, "x-max-utf8-bytes":bounds.pointer_bytes,
      "pattern":"^(?:/(?:[^~]|~[01])*)?$"
    }),
  );
  schemas.insert("FactoryFlowInputSource".to_owned(),json!({"oneOf":[
    tagged("source","node_configuration",[("path",pointer())],&["path"]),
    tagged("source","caller_input",[("path",pointer())],&["path"]),
    tagged("source","predecessor",[("view",schema_ref("FactoryFlowRecordView")),("path",pointer())],&["path"]),
    tagged("source","incoming",[("schema",schema_ref("FactoryImmutableReferenceResource")),("path",pointer())],&["schema","path"]),
    tagged("source","optional_incoming",[("schema",schema_ref("FactoryImmutableReferenceResource")),("path",pointer())],&["schema","path"]),
    tagged("source","work",[("path",pointer())],&["path"]),
    tagged("source","record",[("node",key()),("outcome",key()),("view",schema_ref("FactoryFlowRecordView")),("path",pointer())],&["node","outcome","path"]),
    tagged("source","record_unless_incoming",[("node",key()),("outcome",key()),("view",schema_ref("FactoryFlowRecordView")),("path",pointer()),("schema",schema_ref("FactoryImmutableReferenceResource")),("unless_path",pointer())],&["node","outcome","path","schema"]),
  ]}));
  schemas.insert(
    "FactoryFlowRecordView".to_owned(),
    json!({"type":"string","enum":["input_payload","payload","metadata","primary_artifact"]}),
  );
  schemas.insert(
    "FactoryFlowInputBinding".to_owned(),
    object(
      [
        (
          "sources",
          bounded_map(schema_ref("FactoryFlowInputSource"), bounds.schema_entries),
        ),
        ("mapping", schema_ref("FactoryFlowDataMapping")),
      ],
      &["sources", "mapping"],
    ),
  );
  schemas["FactoryFlowDataMapping"]["x-max-encoded-bytes"] = json!(bounds.mapping_bytes);
  schemas["FactoryFlowInputBinding"]["x-max-encoded-bytes"] = json!(bounds.input_binding_bytes);
}
