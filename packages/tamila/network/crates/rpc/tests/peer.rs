use serde_json::{json, Value};
use std::{sync::{atomic::{AtomicU32, Ordering}, Arc}, time::Duration};
use tamila_rpc::{jsonrpc::*, transports::*, PeerBuilder, RpcError, Transport};

fn math() -> PeerBuilder {
    PeerBuilder::new()
        .method("add", |p| async move {
            let (a, b): (i64, i64) = serde_json::from_value(p).map_err(|e| RpcError::invalid_params(e.to_string()))?;
            Ok(json!(a + b))
        })
        .method("slow", |_| async { tokio::time::sleep(Duration::from_millis(400)).await; Ok(json!("late")) })
        .method("boom", |_| async { panic!("handler roto") })
}

#[tokio::test]
async fn calls_errors_and_concurrency_over_memory() {
    let (ta, tb) = memory_pair();
    let _server = math().spawn(tb);
    let client = PeerBuilder::new().request_timeout(Duration::from_millis(150)).spawn(ta);

    assert_eq!(client.call("add", json!([2, 3])).await.unwrap(), json!(5));
    assert_eq!(client.call_typed::<_, i64>("add", &[10, 32]).await.unwrap(), 42);
    assert_eq!(client.call("nope", Value::Null).await.unwrap_err().code, METHOD_NOT_FOUND);
    assert_eq!(client.call("add", json!(["x"])).await.unwrap_err().code, INVALID_PARAMS);
    assert_eq!(client.call("boom", Value::Null).await.unwrap_err().code, INTERNAL_ERROR, "un pánico no deja al peer colgado");
    assert_eq!(client.call("slow", Value::Null).await.unwrap_err().code, TIMEOUT);

    let mut tasks = Vec::new();
    for i in 0..200i64 {
        let c = client.clone();
        tasks.push(tokio::spawn(async move { c.call("add", json!([i, i])).await.unwrap() }));
    }
    for (i, t) in tasks.into_iter().enumerate() { assert_eq!(t.await.unwrap(), json!(i as i64 * 2)); }
}

#[tokio::test]
async fn bidirectional_and_notifications() {
    let (ta, tb) = memory_pair();
    let hits = Arc::new(AtomicU32::new(0));
    let h = hits.clone();
    let a = PeerBuilder::new().method("who", |_| async { Ok(json!("a")) }).spawn(ta);
    let b = PeerBuilder::new()
        .method("who", |_| async { Ok(json!("b")) })
        .notification("tick", move |p| { let h = h.clone(); async move { h.fetch_add(p["n"].as_u64().unwrap() as u32, Ordering::SeqCst); } })
        .spawn(tb);
    assert_eq!(b.call("who", Value::Null).await.unwrap(), json!("a"));
    assert_eq!(a.call("who", Value::Null).await.unwrap(), json!("b"));
    a.notify("tick", json!({"n": 2})).await.unwrap();
    a.notify("unknown", Value::Null).await.unwrap(); // sin handler: se ignora, sin respuesta
    a.notify("tick", json!({"n": 3})).await.unwrap();
    for _ in 0..50 { if hits.load(Ordering::SeqCst) == 5 { break; } tokio::time::sleep(Duration::from_millis(10)).await; }
    assert_eq!(hits.load(Ordering::SeqCst), 5);
}

#[tokio::test]
async fn invalid_input_gets_null_id_error_and_close_fails_pending() {
    let (ta, tb) = memory_pair();
    let _server = math().spawn(tb);
    let Transport { tx, mut rx } = ta;
    tx.send("{ no es json".into()).await.unwrap();
    let Incoming::Response { id: None, result: Err(e) } = parse(&rx.recv().await.unwrap()).unwrap() else { panic!() };
    assert_eq!(e.code, PARSE_ERROR);
    tx.send("[1,2]".into()).await.unwrap();
    let Incoming::Response { result: Err(e), .. } = parse(&rx.recv().await.unwrap()).unwrap() else { panic!() };
    assert_eq!(e.message, "batch no soportado");

    // cierre del transporte → llamadas pendientes fallan con CLOSED y nuevas llamadas también
    let (ta, tb) = memory_pair();
    let c = PeerBuilder::new().spawn(ta);
    let c2 = c.clone();
    let pending = tokio::spawn(async move { c2.call("x", Value::Null).await });
    tokio::time::sleep(Duration::from_millis(30)).await;
    drop(tb);
    assert_eq!(pending.await.unwrap().unwrap_err().code, CLOSED);
    c.closed().await;
    assert!(c.is_closed());
    assert_eq!(c.call("x", Value::Null).await.unwrap_err().code, CLOSED);
}

#[tokio::test]
async fn over_tcp_framed() {
    let srv = tamila_connection::TcpServer::bind("127.0.0.1:0").await.unwrap();
    let addr = srv.local_addr().unwrap();
    let s = tokio::spawn(async move { let (c, _) = srv.accept().await.unwrap(); math().spawn(from_framed(c)) });
    let client = PeerBuilder::new().spawn(from_framed(tamila_connection::connect(addr).await.unwrap()));
    let _server = s.await.unwrap();
    assert_eq!(client.call("add", json!([1, 1])).await.unwrap(), json!(2));
}

#[tokio::test]
async fn over_websocket() {
    let srv = tamila_ws::WsServer::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/rpc", srv.local_addr().unwrap());
    let (c, s) = tokio::join!(tamila_ws::WsClient::connect(&url, &[]), srv.accept());
    let _server = math().spawn(from_ws(s.unwrap()));
    let client = PeerBuilder::new().spawn(from_ws(c.unwrap()));
    assert_eq!(client.call("add", json!([20, 22])).await.unwrap(), json!(42));
}

#[tokio::test]
async fn over_lines_and_child_process() {
    // líneas sobre duplex en memoria
    let (a, b) = tokio::io::duplex(1 << 16);
    let (ar, aw) = tokio::io::split(a);
    let (br, bw) = tokio::io::split(b);
    let _server = math().spawn(from_lines(br, bw));
    let client = PeerBuilder::new().spawn(from_lines(ar, aw));
    assert_eq!(client.call("add", json!([4, 5])).await.unwrap(), json!(9));

    // `cat` devuelve cada línea tal cual: nuestra notificación vuelve a nosotros y dispara el handler
    let hits = Arc::new(AtomicU32::new(0));
    let h = hits.clone();
    let (t, _child) = spawn_child("cat", &[]).unwrap();
    let p = PeerBuilder::new().notification("echoed", move |_| { let h = h.clone(); async move { h.fetch_add(1, Ordering::SeqCst); } }).spawn(t);
    p.notify("echoed", json!({"k": 1})).await.unwrap();
    for _ in 0..100 { if hits.load(Ordering::SeqCst) == 1 { break; } tokio::time::sleep(Duration::from_millis(20)).await; }
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(spawn_child("/no/existe/binario", &[]).is_err());
}
