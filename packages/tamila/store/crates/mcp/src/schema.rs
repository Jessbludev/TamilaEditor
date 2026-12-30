use serde_json::Value;

fn type_matches(t: &str, v: &Value) -> bool {
    match t {
        "string" => v.is_string(), "boolean" => v.is_boolean(), "object" => v.is_object(), "array" => v.is_array(), "null" => v.is_null(),
        "number" => v.is_number(), "integer" => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|f| f.fract() == 0.0),
        _ => true, // tipos desconocidos: no se rechaza
    }
}

/// Valida `args` contra el subconjunto soportado de `schema`. `null` equivale a `{}`.
pub fn validate_args(schema: &Value, args: &Value) -> Result<(), String> {
    let empty = serde_json::Map::new();
    let obj = match args { Value::Null => &empty, Value::Object(o) => o, _ => return Err("`arguments` debe ser un objeto".into()) };
    if schema.get("type").and_then(Value::as_str).is_some_and(|t| t != "object") { return Ok(()); }
    for r in schema.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
        if !obj.contains_key(r) { return Err(format!("falta el argumento requerido `{r}`")); }
    }
    let props = schema.get("properties").and_then(Value::as_object);
    let closed = schema.get("additionalProperties") == Some(&Value::Bool(false));
    for (k, v) in obj {
        match props.and_then(|p| p.get(k)) {
            Some(ps) => {
                let ok = match ps.get("type") {
                    Some(Value::String(t)) => type_matches(t, v),
                    Some(Value::Array(ts)) => ts.iter().filter_map(Value::as_str).any(|t| type_matches(t, v)),
                    _ => true,
                };
                if !ok { return Err(format!("el argumento `{k}` no tiene el tipo esperado ({})", ps["type"])); }
                if let (Some(Value::Array(allowed)), true) = (ps.get("enum"), true) {
                    if !allowed.contains(v) { return Err(format!("el argumento `{k}` no es uno de los valores permitidos")); }
                }
            }
            None if closed => return Err(format!("argumento no permitido `{k}`")),
            None => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn schema_subset() {
        let s = json!({"type":"object","required":["a"],"properties":{"a":{"type":"integer"},"b":{"type":["string","null"]},"m":{"enum":["x","y"]}},"additionalProperties":false});
        assert!(validate_args(&s, &json!({"a": 1, "b": "t", "m": "x"})).is_ok());
        assert!(validate_args(&s, &json!({"a": 2.0, "b": null})).is_ok());
        for (bad, why) in [
            (json!({}), "requerido"), (json!({"a": "1"}), "tipo"), (json!({"a": 1.5}), "entero"), (json!({"a": 1, "b": 3}), "unión"),
            (json!({"a": 1, "zz": 1}), "extra"), (json!({"a": 1, "m": "z"}), "enum"), (json!([1]), "no objeto"),
        ] { assert!(validate_args(&s, &bad).is_err(), "{why}"); }
        assert!(validate_args(&json!({"type":"object"}), &Value::Null).is_ok());
        assert!(validate_args(&json!({"required":["a"]}), &Value::Null).is_err());
        assert!(validate_args(&json!({"type":"object","properties":{"a":{"type":"string"}}}), &json!({"a": "x", "extra": 1})).is_ok(), "extra permitido por defecto");
    }
}
