use serde_json::{json, Value};
use std::time::Duration;
use tamila_manifest::Manifest;
use tamila_mcp::*;
use tamila_rpc::{jsonrpc::*, transports::*, PeerBuilder};

fn server() -> McpServer {
    McpServer::new("srv", "0.1.0")
        .instructions("usa add")
        .tool(ToolDef::new("add", "suma", json!({"type":"object","required":["a","b"],"properties":{"a":{"type":"integer"},"b":{"type":"integer"}},"additionalProperties":false})), |a| async move {
            Ok((a["a"].as_i64().unwrap() + a["b"].as_i64().unwrap()).to_string())
        })
        .tool(ToolDef::new("fail", "siempre falla", json!({"type":"object"})), |_| async { Err("no se pudo".to_string()) })
        .resource(ResourceDef { uri: "mem://notes".into(), name: "notes".into(), description: "".into(), mime_type: "text/plain".into() }, || async { Ok("contenido".to_string()) })
}

async fn pair() -> McpClient {
    let (a, b) = memory_pair();
    let _p = server().serve(b);
    McpClient::connect(a, "cli", "1.0").await.unwrap()
}

#[tokio::test]
async fn full_session_over_memory() {
    let c = pair().await;
    assert_eq!((c.server.name.as_str(), c.protocol_version.as_str(), c.instructions.as_deref()), ("srv", LATEST_VERSION, Some("usa add")));
    assert!(c.capabilities["tools"].is_object() && c.capabilities["resources"].is_object());
    c.ping().await.unwrap();

    let tools = c.list_tools().await.unwrap();
    assert_eq!(tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["add", "fail"]);
    let out = c.call_tool("add", json!({"a": 40, "b": 2})).await.unwrap();
    assert_eq!((out.text().as_str(), out.is_error), ("42", false));
    let out = c.call_tool("fail", Value::Null).await.unwrap();
    assert_eq!((out.text().as_str(), out.is_error), ("no se pudo", true), "error de la tool = resultado isError, no error de protocolo");

    // validación de argumentos y tools inexistentes → INVALID_PARAMS
    for (name, args) in [("add", json!({"a": 1})), ("add", json!({"a": "x", "b": 2})), ("add", json!({"a": 1, "b": 2, "c": 3})), ("nope", json!({}))] {
        match c.call_tool(name, args).await { Err(McpError::Rpc(e)) => assert_eq!(e.code, INVALID_PARAMS), other => panic!("{name}: {other:?}") }
    }

    assert_eq!(c.list_resources().await.unwrap()[0].uri, "mem://notes");
    assert_eq!(c.read_resource("mem://notes").await.unwrap(), "contenido");
    match c.read_resource("mem://zzz").await { Err(McpError::Rpc(e)) => assert_eq!(e.code, RESOURCE_NOT_FOUND), o => panic!("{o:?}") }
}

#[tokio::test]
async fn version_negotiation_and_initialize_required() {
    let (a, b) = memory_pair();
    let _p = server().serve(b);
    let old = McpClient::connect_with(a, "cli", "1", "2024-11-05").await.unwrap();
    assert_eq!(old.protocol_version, "2024-11-05");

    let (a, b) = memory_pair();
    let _p = server().serve(b);
    let future = McpClient::connect_with(a, "cli", "1", "2099-01-01").await.unwrap();
    assert_eq!(future.protocol_version, LATEST_VERSION, "versión desconocida → el servidor propone la suya");

    // sin initialize no hay tools
    let (a, b) = memory_pair();
    let _p = server().serve(b);
    let raw = PeerBuilder::new().request_timeout(Duration::from_secs(2)).spawn(a);
    assert_eq!(raw.call("tools/list", Value::Null).await.unwrap_err().code, INVALID_REQUEST);
    raw.call("initialize", json!({"protocolVersion": LATEST_VERSION})).await.unwrap();
    assert!(raw.call("tools/list", Value::Null).await.is_ok());

    // un servidor que responde una versión desconocida es rechazado por el cliente
    let (a, b) = memory_pair();
    let _liar = PeerBuilder::new().method("initialize", |_| async { Ok(json!({"protocolVersion": "1999-01-01", "capabilities": {}, "serverInfo": {"name": "x", "version": "1"}})) }).spawn(b);
    assert!(matches!(McpClient::connect(a, "c", "1").await, Err(McpError::UnsupportedVersion(_))));
}

fn manifest(extra_caps: &str, transport: &str) -> Manifest {
    Manifest::parse(&format!("id=\"acme.srv\"\nname=\"S\"\nversion=\"1.0.0\"\nkind=\"mcp\"\nentry=\"README.md\"\n[capabilities]\n{extra_caps}\n[mcp.transport]\n{transport}")).unwrap()
}

#[tokio::test]
async fn manifest_capabilities_gate_connections() {
    let stdio = "type=\"stdio\"\ncommand=\"/bin/true\"";
    let denied = |r: Result<(McpClient, Option<tokio::process::Child>)>| matches!(r, Err(McpError::Denied(_)));
    assert!(denied(McpClient::connect_manifest(&manifest("spawn = false", stdio), "c", "1").await), "stdio sin spawn");
    assert!(denied(McpClient::connect_manifest(&manifest("net_hosts = [\"otro.dev\"]", "type=\"ws\"\nurl=\"ws://127.0.0.1:9\""), "c", "1").await), "host fuera de net_hosts");

    // ws permitido: servidor real en loopback
    let srv = tamila_ws::WsServer::bind("127.0.0.1:0").await.unwrap();
    let port = srv.local_addr().unwrap().port();
    let accept = tokio::spawn(async move { server().serve(from_ws(srv.accept().await.unwrap())) });
    let m = manifest("net_hosts = [\"127.0.0.1\"]", &format!("type=\"ws\"\nurl=\"ws://127.0.0.1:{port}/mcp\""));
    let (c, child) = McpClient::connect_manifest(&m, "c", "1").await.unwrap();
    assert!(child.is_none());
    assert_eq!(c.call_tool("add", json!({"a": 1, "b": 1})).await.unwrap().text(), "2");
    let _server_peer = accept.await.unwrap();
}

#[tokio::test]
async fn stdio_child_process_end_to_end() {
    let exe = env!("CARGO_BIN_EXE_tamila-mcp-demo");
    let m = manifest("spawn = true", &format!("type=\"stdio\"\ncommand=\"{exe}\""));
    let (c, child) = McpClient::connect_manifest(&m, "c", "1").await.unwrap();
    assert!(child.is_some());
    assert_eq!(c.server.name, "tamila-demo");
    assert_eq!(c.call_tool("add", json!({"a": 20, "b": 22})).await.unwrap().text(), "42");
    assert_eq!(c.read_resource("demo://readme").await.unwrap(), "hola desde el recurso");
}
