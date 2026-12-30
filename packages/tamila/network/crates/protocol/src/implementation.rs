use crate::{groups::Group, types::*, ProtocolError, Result};
use std::collections::HashMap;
use tamila_b3::Hash;
use tamila_proto::{BufReader, BufWriter, Contract, Envelope, ProtoError, FLAG_ERROR, FLAG_RESPONSE};

pub const OPEN_PROJECT_ID: u32 = 0x0101;
pub const PROJECT_OPENED_ID: u32 = 0x0102;
pub const CLOSE_PROJECT_ID: u32 = 0x0103;
pub const ASSET_CHANGED_ID: u32 = 0x0201;
pub const IMPORT_ASSET_ID: u32 = 0x0202;
pub const ASSET_IMPORTED_ID: u32 = 0x0203;
pub const INSTALL_PLUGIN_ID: u32 = 0x0301;
pub const PLUGIN_STATE_CHANGED_ID: u32 = 0x0302;
pub const LOG_LINE_ID: u32 = 0x0401;
pub const ACK_ID: u32 = 0x0F01;
pub const FAILURE_ID: u32 = 0x0F02;

const PATH_MAX: usize = 4096;
const NAME_MAX: usize = 256;
const MSG_MAX: usize = 64 * 1024;

fn hash(r: &mut BufReader<'_>) -> tamila_proto::Result<Hash> { Ok(Hash::from_bytes(r.raw(32)?.try_into().unwrap())) }
fn tag<T>(v: u8, table: &[T]) -> tamila_proto::Result<T> where T: Copy { table.get(v as usize).copied().ok_or(ProtoError::BadTag(v)) }

impl Contract for OpenProject {
    const ID: u32 = OPEN_PROJECT_ID;
    const NAME: &'static str = "OpenProject";
    const SCHEMA: &'static str = "OpenProject{path:str}";
    fn encode(&self, w: &mut BufWriter) { w.str(&self.path); }
    fn decode(r: &mut BufReader<'_>) -> tamila_proto::Result<Self> { Ok(Self { path: r.str_max(PATH_MAX)?.into() }) }
}
impl Contract for ProjectOpened {
    const ID: u32 = PROJECT_OPENED_ID;
    const NAME: &'static str = "ProjectOpened";
    const SCHEMA: &'static str = "ProjectOpened{id:u64,name:str,asset_count:u32}";
    fn encode(&self, w: &mut BufWriter) { w.u64(self.id.0).str(&self.name).u32(self.asset_count); }
    fn decode(r: &mut BufReader<'_>) -> tamila_proto::Result<Self> { Ok(Self { id: ProjectId(r.u64()?), name: r.str_max(NAME_MAX)?.into(), asset_count: r.u32()? }) }
}
impl Contract for CloseProject {
    const ID: u32 = CLOSE_PROJECT_ID;
    const NAME: &'static str = "CloseProject";
    const SCHEMA: &'static str = "CloseProject{id:u64}";
    fn encode(&self, w: &mut BufWriter) { w.u64(self.id.0); }
    fn decode(r: &mut BufReader<'_>) -> tamila_proto::Result<Self> { Ok(Self { id: ProjectId(r.u64()?) }) }
}
impl Contract for AssetChanged {
    const ID: u32 = ASSET_CHANGED_ID;
    const NAME: &'static str = "AssetChanged";
    const SCHEMA: &'static str = "AssetChanged{project:u64,path:str,kind:u8,hash:h32,size:u64}";
    fn encode(&self, w: &mut BufWriter) { w.u64(self.project.0).str(&self.path).u8(self.kind as u8).raw(self.hash.as_bytes()).u64(self.size); }
    fn decode(r: &mut BufReader<'_>) -> tamila_proto::Result<Self> {
        Ok(Self {
            project: ProjectId(r.u64()?), path: r.str_max(PATH_MAX)?.into(),
            kind: tag(r.u8()?, &[ChangeKind::Created, ChangeKind::Modified, ChangeKind::Deleted])?, hash: hash(r)?, size: r.u64()?,
        })
    }
}
impl Contract for ImportAsset {
    const ID: u32 = IMPORT_ASSET_ID;
    const NAME: &'static str = "ImportAsset";
    const SCHEMA: &'static str = "ImportAsset{project:u64,source:str,dest:str}";
    fn encode(&self, w: &mut BufWriter) { w.u64(self.project.0).str(&self.source).str(&self.dest); }
    fn decode(r: &mut BufReader<'_>) -> tamila_proto::Result<Self> {
        Ok(Self { project: ProjectId(r.u64()?), source: r.str_max(PATH_MAX)?.into(), dest: r.str_max(PATH_MAX)?.into() })
    }
}
impl Contract for AssetImported {
    const ID: u32 = ASSET_IMPORTED_ID;
    const NAME: &'static str = "AssetImported";
    const SCHEMA: &'static str = "AssetImported{project:u64,dest:str,hash:h32}";
    fn encode(&self, w: &mut BufWriter) { w.u64(self.project.0).str(&self.dest).raw(self.hash.as_bytes()); }
    fn decode(r: &mut BufReader<'_>) -> tamila_proto::Result<Self> { Ok(Self { project: ProjectId(r.u64()?), dest: r.str_max(PATH_MAX)?.into(), hash: hash(r)? }) }
}
impl Contract for InstallPlugin {
    const ID: u32 = INSTALL_PLUGIN_ID;
    const NAME: &'static str = "InstallPlugin";
    const SCHEMA: &'static str = "InstallPlugin{id:str,version:str}";
    fn encode(&self, w: &mut BufWriter) { w.str(&self.id).str(&self.version); }
    fn decode(r: &mut BufReader<'_>) -> tamila_proto::Result<Self> { Ok(Self { id: r.str_max(NAME_MAX)?.into(), version: r.str_max(64)?.into() }) }
}
impl Contract for PluginStateChanged {
    const ID: u32 = PLUGIN_STATE_CHANGED_ID;
    const NAME: &'static str = "PluginStateChanged";
    const SCHEMA: &'static str = "PluginStateChanged{id:str,state:u8,detail:opt<str>}";
    fn encode(&self, w: &mut BufWriter) {
        w.str(&self.id).u8(self.state as u8);
        match &self.detail { Some(d) => { w.bool(true).str(d); } None => { w.bool(false); } }
    }
    fn decode(r: &mut BufReader<'_>) -> tamila_proto::Result<Self> {
        let id = r.str_max(NAME_MAX)?.to_string();
        let state = tag(r.u8()?, &[PluginState::Installed, PluginState::Enabled, PluginState::Disabled, PluginState::Failed, PluginState::Removed])?;
        let detail = if r.bool()? { Some(r.str_max(MSG_MAX)?.to_string()) } else { None };
        Ok(Self { id, state, detail })
    }
}
impl Contract for LogLine {
    const ID: u32 = LOG_LINE_ID;
    const NAME: &'static str = "LogLine";
    const SCHEMA: &'static str = "LogLine{level:u8,target:str,message:str,ts_ms:u64}";
    fn encode(&self, w: &mut BufWriter) { w.u8(self.level as u8).str(&self.target).str(&self.message).u64(self.ts_ms); }
    fn decode(r: &mut BufReader<'_>) -> tamila_proto::Result<Self> {
        Ok(Self {
            level: tag(r.u8()?, &[LogLevel::Trace, LogLevel::Debug, LogLevel::Info, LogLevel::Warn, LogLevel::Error])?,
            target: r.str_max(NAME_MAX)?.into(), message: r.str_max(MSG_MAX)?.into(), ts_ms: r.u64()?,
        })
    }
}
impl Contract for Ack {
    const ID: u32 = ACK_ID;
    const NAME: &'static str = "Ack";
    const SCHEMA: &'static str = "Ack{}";
    fn encode(&self, _: &mut BufWriter) {}
    fn decode(_: &mut BufReader<'_>) -> tamila_proto::Result<Self> { Ok(Ack) }
}
impl Contract for Failure {
    const ID: u32 = FAILURE_ID;
    const NAME: &'static str = "Failure";
    const SCHEMA: &'static str = "Failure{code:u16,message:str}";
    fn encode(&self, w: &mut BufWriter) { w.u16(self.code).str(&self.message); }
    fn decode(r: &mut BufReader<'_>) -> tamila_proto::Result<Self> { Ok(Self { code: r.u16()?, message: r.str_max(MSG_MAX)?.into() }) }
}

/// Unión de todos los mensajes del protocolo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    OpenProject(OpenProject),
    ProjectOpened(ProjectOpened),
    CloseProject(CloseProject),
    AssetChanged(AssetChanged),
    ImportAsset(ImportAsset),
    AssetImported(AssetImported),
    InstallPlugin(InstallPlugin),
    PluginStateChanged(PluginStateChanged),
    LogLine(LogLine),
    Ack(Ack),
    Failure(Failure),
}

macro_rules! each_message {
    ($m:expr, $v:ident => $body:expr) => {
        match $m {
            Message::OpenProject($v) => $body, Message::ProjectOpened($v) => $body, Message::CloseProject($v) => $body,
            Message::AssetChanged($v) => $body, Message::ImportAsset($v) => $body, Message::AssetImported($v) => $body,
            Message::InstallPlugin($v) => $body, Message::PluginStateChanged($v) => $body, Message::LogLine($v) => $body,
            Message::Ack($v) => $body, Message::Failure($v) => $body,
        }
    };
}

impl Message {
    pub fn id(&self) -> u32 {
        match self {
            Message::OpenProject(_) => OPEN_PROJECT_ID, Message::ProjectOpened(_) => PROJECT_OPENED_ID, Message::CloseProject(_) => CLOSE_PROJECT_ID,
            Message::AssetChanged(_) => ASSET_CHANGED_ID, Message::ImportAsset(_) => IMPORT_ASSET_ID, Message::AssetImported(_) => ASSET_IMPORTED_ID,
            Message::InstallPlugin(_) => INSTALL_PLUGIN_ID, Message::PluginStateChanged(_) => PLUGIN_STATE_CHANGED_ID,
            Message::LogLine(_) => LOG_LINE_ID, Message::Ack(_) => ACK_ID, Message::Failure(_) => FAILURE_ID,
        }
    }
    pub fn group(&self) -> Group { Group::of(self.id()).expect("todos los ids pertenecen a un grupo") }

    pub fn to_envelope(&self, flags: u8, correlation: u32) -> Envelope { each_message!(self, m => Envelope::seal(m, flags, correlation)) }

    pub fn from_envelope(e: &Envelope) -> Result<Self> {
        Ok(match e.msg_id {
            OPEN_PROJECT_ID => Message::OpenProject(e.open()?), PROJECT_OPENED_ID => Message::ProjectOpened(e.open()?),
            CLOSE_PROJECT_ID => Message::CloseProject(e.open()?), ASSET_CHANGED_ID => Message::AssetChanged(e.open()?),
            IMPORT_ASSET_ID => Message::ImportAsset(e.open()?), ASSET_IMPORTED_ID => Message::AssetImported(e.open()?),
            INSTALL_PLUGIN_ID => Message::InstallPlugin(e.open()?), PLUGIN_STATE_CHANGED_ID => Message::PluginStateChanged(e.open()?),
            LOG_LINE_ID => Message::LogLine(e.open()?), ACK_ID => Message::Ack(e.open()?), FAILURE_ID => Message::Failure(e.open()?),
            other => return Err(ProtocolError::UnknownMessage(other)),
        })
    }
}

type Handler = Box<dyn FnMut(Message) -> std::result::Result<Option<Message>, Failure> + Send>;

/// Reparte mensajes entrantes a un handler por grupo y construye la respuesta con la misma
/// correlación. Un `Err(Failure)` del handler sale como `Failure` con `FLAG_ERROR`.
#[derive(Default)]
pub struct Dispatcher {
    handlers: HashMap<Group, Handler>,
}

impl Dispatcher {
    pub fn new() -> Self { Self::default() }
    pub fn on(mut self, g: Group, h: impl FnMut(Message) -> std::result::Result<Option<Message>, Failure> + Send + 'static) -> Self {
        self.handlers.insert(g, Box::new(h));
        self
    }

    /// `Ok(None)` = no hay respuesta (notificación atendida).
    pub fn dispatch(&mut self, env: &Envelope) -> Result<Option<Envelope>> {
        let msg = Message::from_envelope(env)?;
        let fail = |code, message: &str| Some(Message::Failure(Failure { code, message: message.into() }).to_envelope(FLAG_RESPONSE | FLAG_ERROR, env.correlation));
        let Some(h) = self.handlers.get_mut(&msg.group()) else {
            return Ok(fail(codes::NOT_FOUND, &format!("sin handler para el grupo {}", msg.group().name())));
        };
        Ok(match h(msg) {
            Ok(Some(reply)) => Some(reply.to_envelope(FLAG_RESPONSE, env.correlation)),
            Ok(None) => None,
            Err(f) => Some(Message::Failure(f).to_envelope(FLAG_RESPONSE | FLAG_ERROR, env.correlation)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::groups::{registry, schema_digest, ALL_IDS};
    use tamila_proto::FLAG_REQUEST;

    fn samples() -> Vec<Message> {
        let h = tamila_b3::hash(b"asset");
        vec![
            Message::OpenProject(OpenProject { path: "/home/u/game".into() }),
            Message::ProjectOpened(ProjectOpened { id: ProjectId(7), name: "game".into(), asset_count: 1234 }),
            Message::CloseProject(CloseProject { id: ProjectId(7) }),
            Message::AssetChanged(AssetChanged { project: ProjectId(7), path: "tex/a.png".into(), kind: ChangeKind::Modified, hash: h, size: 4096 }),
            Message::ImportAsset(ImportAsset { project: ProjectId(7), source: "/tmp/a.glb".into(), dest: "models/a.glb".into() }),
            Message::AssetImported(AssetImported { project: ProjectId(7), dest: "models/a.glb".into(), hash: h }),
            Message::InstallPlugin(InstallPlugin { id: "acme.tools".into(), version: "1.2.3".into() }),
            Message::PluginStateChanged(PluginStateChanged { id: "acme.tools".into(), state: PluginState::Failed, detail: Some("wasm trap".into()) }),
            Message::PluginStateChanged(PluginStateChanged { id: "acme.tools".into(), state: PluginState::Enabled, detail: None }),
            Message::LogLine(LogLine { level: LogLevel::Warn, target: "assets".into(), message: "lento".into(), ts_ms: 1_700_000_000_000 }),
            Message::Ack(Ack),
            Message::Failure(Failure { code: 404, message: "x".into() }),
        ]
    }

    #[test]
    fn every_message_roundtrips_and_has_consistent_id() {
        for m in samples() {
            let env = m.to_envelope(FLAG_REQUEST, 9);
            assert_eq!(env.msg_id, m.id());
            let back = Envelope::from_bytes(&env.to_bytes()).unwrap();
            assert_eq!(Message::from_envelope(&back).unwrap(), m);
            let (lo, hi) = m.group().id_range();
            assert!((lo..=hi).contains(&m.id()));
        }
    }

    #[test]
    fn truncated_and_hostile_payloads_never_panic() {
        for m in samples() {
            let env = m.to_envelope(0, 0);
            for n in 0..env.payload.len() {
                let cut = Envelope { payload: env.payload[..n].to_vec(), ..env.clone() };
                assert!(Message::from_envelope(&cut).is_err(), "{m:?} con {n} bytes");
            }
        }
        let bad_tag = Envelope { msg_id: ASSET_CHANGED_ID, flags: 0, correlation: 0, payload: { let mut w = BufWriter::new(); w.u64(1).str("p").u8(9); w.into_vec() } };
        assert!(Message::from_envelope(&bad_tag).is_err());
        let long = Envelope { msg_id: OPEN_PROJECT_ID, flags: 0, correlation: 0, payload: { let mut w = BufWriter::new(); w.str(&"x".repeat(5000)); w.into_vec() } };
        assert!(Message::from_envelope(&long).is_err(), "los paths largos se rechazan");
        assert!(matches!(Message::from_envelope(&Envelope { msg_id: 0xBEEF, flags: 0, correlation: 0, payload: vec![] }), Err(ProtocolError::UnknownMessage(0xBEEF))));
    }

    #[test]
    fn registry_covers_all_ids_without_clashes() {
        let r = registry();
        assert_eq!(r.len(), ALL_IDS.len());
        for id in ALL_IDS { assert!(r.name_of(id).is_some(), "{id:#x}"); assert!(Group::of(id).is_some()); }
        assert_eq!(Group::of(0x0001), None, "grupo 0 reservado al control plane");
        assert_eq!(Group::of(0x1_0101), None);
        // el digest fija los esquemas: si este test falla, el wire cambió y hay que subir la versión del protocolo
        assert_eq!(schema_digest().to_hex(), GOLDEN_DIGEST, "cambió algún esquema");
    }

    #[test]
    fn dispatcher_routes_replies_and_errors() {
        let mut d = Dispatcher::new()
            .on(Group::Project, |m| match m {
                Message::OpenProject(o) if o.path == "/ok" => Ok(Some(Message::ProjectOpened(ProjectOpened { id: ProjectId(1), name: "ok".into(), asset_count: 0 }))),
                Message::OpenProject(_) => Err(Failure { code: codes::NOT_FOUND, message: "no existe".into() }),
                _ => Ok(Some(Message::Ack(Ack))),
            })
            .on(Group::Diagnostics, |_| Ok(None));
        let req = |m: Message, c| m.to_envelope(FLAG_REQUEST, c);

        let r = d.dispatch(&req(Message::OpenProject(OpenProject { path: "/ok".into() }), 11)).unwrap().unwrap();
        assert_eq!((r.flags, r.correlation, r.msg_id), (FLAG_RESPONSE, 11, PROJECT_OPENED_ID));
        let r = d.dispatch(&req(Message::OpenProject(OpenProject { path: "/no".into() }), 12)).unwrap().unwrap();
        assert_eq!((r.flags, r.correlation), (FLAG_RESPONSE | FLAG_ERROR, 12));
        assert_eq!(Message::from_envelope(&r).unwrap(), Message::Failure(Failure { code: 404, message: "no existe".into() }));
        assert!(d.dispatch(&req(Message::LogLine(LogLine { level: LogLevel::Info, target: "t".into(), message: "m".into(), ts_ms: 0 }), 0)).unwrap().is_none());
        let r = d.dispatch(&req(Message::InstallPlugin(InstallPlugin { id: "a.b".into(), version: "1.0.0".into() }), 13)).unwrap().unwrap();
        assert_eq!(r.flags & FLAG_ERROR, FLAG_ERROR, "grupo sin handler → Failure 404");
        assert!(d.dispatch(&Envelope { msg_id: 0x7777, flags: 0, correlation: 0, payload: vec![] }).is_err());
    }

    const GOLDEN_DIGEST: &str = "4781aafa461ce9511ee14298b11261344b0365d8448751502d43c4d2fc0294e6";
}
