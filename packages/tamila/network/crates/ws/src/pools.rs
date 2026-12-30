//! Pool de sockets: ids estables, broadcast sin bloqueo y eventos agregados en un único canal.
use crate::{sockets::{WsMessage, WsSender, WsSocket}, Result, WsError};
use std::{collections::HashMap, sync::{atomic::{AtomicU64, Ordering}, Arc, Mutex}};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SocketId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PoolEvent {
    Connected(SocketId),
    Message(SocketId, WsMessage),
    Disconnected(SocketId),
}

#[derive(Clone)]
pub struct SocketPool {
    inner: Arc<Inner>,
}
struct Inner {
    socks: Mutex<HashMap<SocketId, WsSender>>,
    next: AtomicU64,
    max: usize,
    events: mpsc::Sender<PoolEvent>,
}

impl SocketPool {
    pub fn new(max_sockets: usize) -> (Self, mpsc::Receiver<PoolEvent>) {
        let (tx, rx) = mpsc::channel(1024);
        (Self { inner: Arc::new(Inner { socks: Mutex::new(HashMap::new()), next: AtomicU64::new(1), max: max_sockets, events: tx }) }, rx)
    }

    pub fn len(&self) -> usize { self.inner.socks.lock().unwrap().len() }
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    pub fn ids(&self) -> Vec<SocketId> { let mut v: Vec<_> = self.inner.socks.lock().unwrap().keys().copied().collect(); v.sort(); v }

    /// Registra el socket y reenvía sus mensajes como `PoolEvent`s.
    pub async fn add(&self, socket: WsSocket) -> Result<SocketId> {
        let id = SocketId(self.inner.next.fetch_add(1, Ordering::Relaxed));
        let (tx, mut rx) = socket.into_parts();
        {
            let mut m = self.inner.socks.lock().unwrap();
            if m.len() >= self.inner.max { return Err(WsError::PoolFull(self.inner.max)); }
            m.insert(id, tx);
        }
        let inner = self.inner.clone();
        let _ = inner.events.send(PoolEvent::Connected(id)).await;
        tokio::spawn(async move {
            while let Some(m) = rx.recv().await {
                if inner.events.send(PoolEvent::Message(id, m)).await.is_err() { break; }
            }
            inner.socks.lock().unwrap().remove(&id);
            let _ = inner.events.send(PoolEvent::Disconnected(id)).await;
        });
        Ok(id)
    }

    pub async fn send_to(&self, id: SocketId, m: WsMessage) -> Result<()> {
        let tx = self.inner.socks.lock().unwrap().get(&id).cloned().ok_or(WsError::UnknownSocket(id.0))?;
        tx.send(m).await
    }

    /// Envía a todos sin bloquear: los consumidores lentos (cola llena) pierden el mensaje.
    /// Devuelve `(entregados, descartados)`.
    pub fn broadcast(&self, m: &WsMessage, except: Option<SocketId>) -> (usize, usize) {
        let targets: Vec<(SocketId, WsSender)> = self.inner.socks.lock().unwrap().iter().filter(|(id, _)| Some(**id) != except).map(|(i, s)| (*i, s.clone())).collect();
        let (mut ok, mut dropped) = (0, 0);
        for (_, tx) in targets {
            if tx.try_send(m.clone()).is_ok() { ok += 1 } else { dropped += 1 }
        }
        (ok, dropped)
    }

    /// Quita el socket del pool; al soltar su emisor se cierra la conexión.
    pub fn remove(&self, id: SocketId) -> bool { self.inner.socks.lock().unwrap().remove(&id).is_some() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WsClient, WsServer};
    use std::time::Duration;

    async fn next(rx: &mut mpsc::Receiver<PoolEvent>) -> PoolEvent {
        tokio::time::timeout(Duration::from_secs(3), rx.recv()).await.expect("timeout").expect("canal cerrado")
    }

    #[tokio::test]
    async fn broadcast_events_and_disconnects() {
        let srv = WsServer::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/", srv.local_addr().unwrap());
        let (pool, mut ev) = SocketPool::new(2);

        let (c1, s1) = tokio::join!(WsClient::connect(&url, &[]), srv.accept());
        let (mut c1, id1) = (c1.unwrap(), pool.add(s1.unwrap()).await.unwrap());
        let (c2, s2) = tokio::join!(WsClient::connect(&url, &[]), srv.accept());
        let (mut c2, id2) = (c2.unwrap(), pool.add(s2.unwrap()).await.unwrap());
        assert_eq!((next(&mut ev).await, next(&mut ev).await), (PoolEvent::Connected(id1), PoolEvent::Connected(id2)));
        assert_eq!(pool.len(), 2);

        // límite del pool
        let (_c3, s3) = tokio::join!(WsClient::connect(&url, &[]), srv.accept());
        assert!(matches!(pool.add(s3.unwrap()).await, Err(WsError::PoolFull(2))));

        // broadcast a todos, y con exclusión
        assert_eq!(pool.broadcast(&WsMessage::Text("a".into()), None), (2, 0));
        assert_eq!(c1.recv().await, Some(WsMessage::Text("a".into())));
        assert_eq!(c2.recv().await, Some(WsMessage::Text("a".into())));
        assert_eq!(pool.broadcast(&WsMessage::Text("b".into()), Some(id1)), (1, 0));
        assert_eq!(c2.recv().await, Some(WsMessage::Text("b".into())));

        // mensaje entrante → evento con el id correcto
        c1.send_binary(vec![9]).await.unwrap();
        assert_eq!(next(&mut ev).await, PoolEvent::Message(id1, WsMessage::Binary(vec![9])));
        pool.send_to(id2, WsMessage::Text("solo-2".into())).await.unwrap();
        assert_eq!(c2.recv().await, Some(WsMessage::Text("solo-2".into())));
        assert!(matches!(pool.send_to(SocketId(999), WsMessage::Text(String::new())).await, Err(WsError::UnknownSocket(999))));

        // desconexión del cliente
        drop(c1);
        assert_eq!(next(&mut ev).await, PoolEvent::Disconnected(id1));
        assert_eq!(pool.ids(), vec![id2]);
    }
}
