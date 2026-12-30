use crate::jsonrpc::{self, Id, Incoming, RpcError};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::{collections::HashMap, future::Future, pin::Pin, sync::{atomic::{AtomicI64, Ordering}, Arc, Mutex}, time::Duration};
use tokio::sync::{mpsc, oneshot, watch, Semaphore};

type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send>>;
type Method = Arc<dyn Fn(Value) -> BoxFut<Result<Value, RpcError>> + Send + Sync>;
type Notif = Arc<dyn Fn(Value) -> BoxFut<()> + Send + Sync>;

pub const MAX_MESSAGE: usize = 16 * 1024 * 1024;

/// Extremo de transporte: mensajes JSON (uno por `String`) en ambos sentidos.
pub struct Transport {
    pub tx: mpsc::Sender<String>,
    pub rx: mpsc::Receiver<String>,
}

pub struct PeerBuilder {
    methods: HashMap<String, Method>,
    notifs: HashMap<String, Notif>,
    timeout: Duration,
    max_inflight: usize,
}
impl Default for PeerBuilder {
    fn default() -> Self { Self { methods: HashMap::new(), notifs: HashMap::new(), timeout: Duration::from_secs(30), max_inflight: 64 } }
}

impl PeerBuilder {
    pub fn new() -> Self { Self::default() }
    pub fn request_timeout(mut self, d: Duration) -> Self { self.timeout = d; self }
    /// Máximo de solicitudes entrantes en ejecución; al saturarse se deja de leer del transporte (backpressure).
    pub fn max_inflight(mut self, n: usize) -> Self { self.max_inflight = n.max(1); self }

    pub fn method<F, Fut>(mut self, name: &str, f: F) -> Self
    where F: Fn(Value) -> Fut + Send + Sync + 'static, Fut: Future<Output = Result<Value, RpcError>> + Send + 'static {
        self.methods.insert(name.to_string(), Arc::new(move |p| Box::pin(f(p))));
        self
    }
    pub fn notification<F, Fut>(mut self, name: &str, f: F) -> Self
    where F: Fn(Value) -> Fut + Send + Sync + 'static, Fut: Future<Output = ()> + Send + 'static {
        self.notifs.insert(name.to_string(), Arc::new(move |p| Box::pin(f(p))));
        self
    }

    pub fn spawn(self, t: Transport) -> Peer {
        let (closed_tx, closed_rx) = watch::channel(false);
        let inner = Arc::new(Inner {
            tx: t.tx, pending: Mutex::new(HashMap::new()), next_id: AtomicI64::new(1), timeout: self.timeout,
            methods: self.methods, notifs: self.notifs, closed: closed_tx, sem: Arc::new(Semaphore::new(self.max_inflight)),
        });
        tokio::spawn(run(inner.clone(), t.rx));
        Peer { inner, closed: closed_rx }
    }
}

struct Inner {
    tx: mpsc::Sender<String>,
    pending: Mutex<HashMap<i64, oneshot::Sender<Result<Value, RpcError>>>>,
    next_id: AtomicI64,
    timeout: Duration,
    methods: HashMap<String, Method>,
    notifs: HashMap<String, Notif>,
    closed: watch::Sender<bool>,
    sem: Arc<Semaphore>,
}

#[derive(Clone)]
pub struct Peer {
    inner: Arc<Inner>,
    closed: watch::Receiver<bool>,
}

impl Peer {
    pub fn is_closed(&self) -> bool { *self.closed.borrow() }
    /// Se completa cuando el transporte se cierra.
    pub async fn closed(&self) { let mut r = self.closed.clone(); let _ = r.wait_for(|c| *c).await; }

    pub async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        if self.is_closed() { return Err(RpcError::closed()); }
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.inner.pending.lock().unwrap().insert(id, tx);
        if self.inner.tx.send(jsonrpc::request_json(&Id::Num(id), method, &params)).await.is_err() {
            self.inner.pending.lock().unwrap().remove(&id);
            return Err(RpcError::closed());
        }
        match tokio::time::timeout(self.inner.timeout, rx).await {
            Ok(Ok(r)) => r,
            Ok(Err(_)) => Err(RpcError::closed()),
            Err(_) => { self.inner.pending.lock().unwrap().remove(&id); Err(RpcError::timeout()) }
        }
    }

    pub async fn call_typed<P: Serialize, R: DeserializeOwned>(&self, method: &str, params: &P) -> Result<R, RpcError> {
        let v = self.call(method, serde_json::to_value(params).map_err(|e| RpcError::invalid_params(e.to_string()))?).await?;
        serde_json::from_value(v).map_err(|e| RpcError::internal(format!("respuesta inesperada: {e}")))
    }

    pub async fn notify(&self, method: &str, params: Value) -> Result<(), RpcError> {
        self.inner.tx.send(jsonrpc::notification_json(method, &params)).await.map_err(|_| RpcError::closed())
    }
}

async fn run(inner: Arc<Inner>, mut rx: mpsc::Receiver<String>) {
    while let Some(text) = rx.recv().await {
        if text.len() > MAX_MESSAGE {
            let _ = inner.tx.send(jsonrpc::error_json(None, &RpcError::invalid_request("mensaje demasiado grande"))).await;
            continue;
        }
        match jsonrpc::parse(&text) {
            Err(e) => { let _ = inner.tx.send(jsonrpc::error_json(None, &e)).await; }
            Ok(Incoming::Response { id, result }) => {
                if let Some(Id::Num(n)) = id {
                    if let Some(s) = inner.pending.lock().unwrap().remove(&n) { let _ = s.send(result); }
                }
            }
            Ok(Incoming::Request { id, method, params }) => {
                let permit = inner.sem.clone().acquire_owned().await.unwrap();
                let inner2 = inner.clone();
                tokio::spawn(async move {
                    let _permit = permit;
                    let res = match inner2.methods.get(&method).cloned() {
                        None => Err(RpcError::method_not_found(&method)),
                        // tarea anidada: si el handler entra en pánico respondemos con error en vez de dejar al peer esperando
                        Some(h) => match tokio::spawn(h(params.unwrap_or(Value::Null))).await {
                            Ok(r) => r,
                            Err(_) => Err(RpcError::internal("el handler falló")),
                        },
                    };
                    let msg = match res { Ok(v) => jsonrpc::response_json(&id, &v), Err(e) => jsonrpc::error_json(Some(&id), &e) };
                    let _ = inner2.tx.send(msg).await;
                });
            }
            Ok(Incoming::Notification { method, params }) => {
                if let Some(h) = inner.notifs.get(&method).cloned() {
                    let permit = inner.sem.clone().acquire_owned().await.unwrap();
                    tokio::spawn(async move { let _permit = permit; h(params.unwrap_or(Value::Null)).await; });
                }
            }
        }
    }
    let _ = inner.closed.send(true);
    let pending: Vec<_> = inner.pending.lock().unwrap().drain().collect();
    for (_, s) in pending { let _ = s.send(Err(RpcError::closed())); }
}
