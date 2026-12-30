use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;
pub const INTERNAL_ERROR: i64 = -32603;
/// Códigos de aplicación (rango reservado a implementaciones: -32000..-32099).
pub const TIMEOUT: i64 = -32001;
pub const CLOSED: i64 = -32002;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Id {
    Num(i64),
    Str(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, thiserror::Error)]
#[error("rpc error {code}: {message}")]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self { Self { code, message: message.into(), data: None } }
    pub fn with_data(mut self, data: Value) -> Self { self.data = Some(data); self }
    pub fn parse(m: impl Into<String>) -> Self { Self::new(PARSE_ERROR, m) }
    pub fn invalid_request(m: impl Into<String>) -> Self { Self::new(INVALID_REQUEST, m) }
    pub fn method_not_found(method: &str) -> Self { Self::new(METHOD_NOT_FOUND, format!("método no encontrado: {method}")) }
    pub fn invalid_params(m: impl Into<String>) -> Self { Self::new(INVALID_PARAMS, m) }
    pub fn internal(m: impl Into<String>) -> Self { Self::new(INTERNAL_ERROR, m) }
    pub fn timeout() -> Self { Self::new(TIMEOUT, "tiempo de espera agotado") }
    pub fn closed() -> Self { Self::new(CLOSED, "conexión cerrada") }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Request { id: Id, method: String, params: Option<Value> },
    Notification { method: String, params: Option<Value> },
    Response { id: Option<Id>, result: Result<Value, RpcError> },
}

/// Parsea un mensaje. Los errores son los que hay que devolver al peer (con `id: null`).
pub fn parse(text: &str) -> Result<Incoming, RpcError> {
    let v: Value = serde_json::from_str(text).map_err(|e| RpcError::parse(e.to_string()))?;
    let Value::Object(mut o) = v else {
        return Err(RpcError::invalid_request(if v_is_array(text) { "batch no soportado" } else { "se esperaba un objeto" }));
    };
    if o.get("jsonrpc") != Some(&Value::String("2.0".into())) { return Err(RpcError::invalid_request("falta jsonrpc: \"2.0\"")); }
    let id = match o.remove("id") {
        None => None,
        Some(Value::Null) => None,
        Some(v) => Some(serde_json::from_value::<Id>(v).map_err(|_| RpcError::invalid_request("id inválido"))?),
    };
    if let Some(m) = o.remove("method") {
        let Value::String(method) = m else { return Err(RpcError::invalid_request("method debe ser string")) };
        let params = match o.remove("params") {
            None | Some(Value::Null) => None,
            Some(p @ (Value::Array(_) | Value::Object(_))) => Some(p),
            Some(_) => return Err(RpcError::invalid_request("params debe ser array u objeto")),
        };
        return Ok(match id { Some(id) => Incoming::Request { id, method, params }, None => Incoming::Notification { method, params } });
    }
    match (o.remove("result"), o.remove("error")) {
        (Some(r), None) => Ok(Incoming::Response { id, result: Ok(r) }),
        (None, Some(e)) => Ok(Incoming::Response { id, result: Err(serde_json::from_value(e).map_err(|_| RpcError::invalid_request("error inválido"))?) }),
        _ => Err(RpcError::invalid_request("ni solicitud ni respuesta válida")),
    }
}
fn v_is_array(t: &str) -> bool { t.trim_start().starts_with('[') }

fn with_params(mut o: Value, params: &Value) -> Value {
    if !params.is_null() { o["params"] = params.clone(); }
    o
}
pub fn request_json(id: &Id, method: &str, params: &Value) -> String {
    with_params(json!({"jsonrpc": "2.0", "id": id, "method": method}), params).to_string()
}
pub fn notification_json(method: &str, params: &Value) -> String {
    with_params(json!({"jsonrpc": "2.0", "method": method}), params).to_string()
}
pub fn response_json(id: &Id, result: &Value) -> String { json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string() }
pub fn error_json(id: Option<&Id>, e: &RpcError) -> String { json!({"jsonrpc": "2.0", "id": id, "error": e}).to_string() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_all_shapes() {
        assert_eq!(parse(r#"{"jsonrpc":"2.0","id":1,"method":"m","params":[1]}"#).unwrap(), Incoming::Request { id: Id::Num(1), method: "m".into(), params: Some(json!([1])) });
        assert_eq!(parse(r#"{"jsonrpc":"2.0","id":"a","method":"m"}"#).unwrap(), Incoming::Request { id: Id::Str("a".into()), method: "m".into(), params: None });
        assert_eq!(parse(r#"{"jsonrpc":"2.0","method":"n","params":{"x":1}}"#).unwrap(), Incoming::Notification { method: "n".into(), params: Some(json!({"x":1})) });
        assert_eq!(parse(r#"{"jsonrpc":"2.0","id":3,"result":{"ok":true}}"#).unwrap(), Incoming::Response { id: Some(Id::Num(3)), result: Ok(json!({"ok":true})) });
        let Incoming::Response { result: Err(e), .. } = parse(r#"{"jsonrpc":"2.0","id":3,"error":{"code":-1,"message":"x","data":5}}"#).unwrap() else { panic!() };
        assert_eq!((e.code, e.data), (-1, Some(json!(5))));
    }

    #[test]
    fn parse_rejects_invalid() {
        for (t, code) in [
            ("{", PARSE_ERROR), ("[1]", INVALID_REQUEST), ("5", INVALID_REQUEST),
            (r#"{"id":1,"method":"m"}"#, INVALID_REQUEST), (r#"{"jsonrpc":"1.0","method":"m"}"#, INVALID_REQUEST),
            (r#"{"jsonrpc":"2.0","method":5}"#, INVALID_REQUEST), (r#"{"jsonrpc":"2.0","method":"m","params":3}"#, INVALID_REQUEST),
            (r#"{"jsonrpc":"2.0","id":1.5,"method":"m"}"#, INVALID_REQUEST), (r#"{"jsonrpc":"2.0","id":1}"#, INVALID_REQUEST),
            (r#"{"jsonrpc":"2.0","id":1,"result":1,"error":{"code":1,"message":"x"}}"#, INVALID_REQUEST),
        ] { assert_eq!(parse(t).unwrap_err().code, code, "{t}"); }
    }

    #[test]
    fn serializers_roundtrip_through_parse() {
        let id = Id::Num(7);
        assert!(matches!(parse(&request_json(&id, "m", &json!({"a":1}))).unwrap(), Incoming::Request { .. }));
        assert!(matches!(parse(&notification_json("n", &Value::Null)).unwrap(), Incoming::Notification { params: None, .. }));
        assert!(matches!(parse(&response_json(&id, &json!(1))).unwrap(), Incoming::Response { result: Ok(_), .. }));
        let e = error_json(None, &RpcError::parse("x"));
        assert!(e.contains("\"id\":null"));
        assert!(matches!(parse(&e).unwrap(), Incoming::Response { id: None, result: Err(_) }));
    }
}
