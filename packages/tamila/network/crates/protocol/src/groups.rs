use crate::implementation::{
    ACK_ID, ASSET_CHANGED_ID, ASSET_IMPORTED_ID, CLOSE_PROJECT_ID, FAILURE_ID, IMPORT_ASSET_ID, INSTALL_PLUGIN_ID, LOG_LINE_ID,
    OPEN_PROJECT_ID, PLUGIN_STATE_CHANGED_ID, PROJECT_OPENED_ID,
};
use crate::types::*;
use tamila_b3::Hash;
use tamila_proto::{Contract, Registry};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Group {
    Project = 0x01,
    Asset = 0x02,
    Plugin = 0x03,
    Diagnostics = 0x04,
    Generic = 0x0F,
}

impl Group {
    pub const ALL: [Group; 5] = [Group::Project, Group::Asset, Group::Plugin, Group::Diagnostics, Group::Generic];
    /// Grupo al que pertenece un id de mensaje (`None` si no es de este protocolo).
    pub fn of(msg_id: u32) -> Option<Group> {
        if msg_id > 0xFFFF { return None; }
        Self::ALL.into_iter().find(|g| *g as u32 == msg_id >> 8)
    }
    /// Rango `[inicio, fin]` inclusivo de ids del grupo.
    pub fn id_range(self) -> (u32, u32) { ((self as u32) << 8, ((self as u32) << 8) | 0xFF) }
    pub fn name(self) -> &'static str {
        match self { Group::Project => "project", Group::Asset => "asset", Group::Plugin => "plugin", Group::Diagnostics => "diagnostics", Group::Generic => "generic" }
    }
}

/// Registro con todos los contratos del protocolo.
pub fn registry() -> Registry {
    let mut r = Registry::new();
    r.register::<OpenProject>().unwrap().register::<ProjectOpened>().unwrap().register::<CloseProject>().unwrap()
        .register::<AssetChanged>().unwrap().register::<ImportAsset>().unwrap().register::<AssetImported>().unwrap()
        .register::<InstallPlugin>().unwrap().register::<PluginStateChanged>().unwrap()
        .register::<LogLine>().unwrap().register::<Ack>().unwrap().register::<Failure>().unwrap();
    r
}

/// Digest de esquemas para el handshake (`client_handshake(.., schema_digest, ..)`): dos peers con
/// versiones incompatibles del protocolo se rechazan al conectar en vez de fallar en medio de una sesión.
pub fn schema_digest() -> Hash { registry().digest() }

/// Todos los ids definidos (para tests y herramientas).
pub const ALL_IDS: [u32; 11] = [
    OPEN_PROJECT_ID, PROJECT_OPENED_ID, CLOSE_PROJECT_ID, ASSET_CHANGED_ID, IMPORT_ASSET_ID, ASSET_IMPORTED_ID,
    INSTALL_PLUGIN_ID, PLUGIN_STATE_CHANGED_ID, LOG_LINE_ID, ACK_ID, FAILURE_ID,
];

const _: () = {
    // OpenProject::ID etc. deben coincidir con las constantes (comprobado en tests); aquí solo se fija el rango.
    assert!(OPEN_PROJECT_ID >> 8 == Group::Project as u32);
    assert!(ASSET_CHANGED_ID >> 8 == Group::Asset as u32);
    assert!(INSTALL_PLUGIN_ID >> 8 == Group::Plugin as u32);
    assert!(LOG_LINE_ID >> 8 == Group::Diagnostics as u32);
    assert!(ACK_ID >> 8 == Group::Generic as u32);
};

#[allow(dead_code)]
fn _assert_contracts() {
    fn is<C: Contract>() {}
    is::<OpenProject>();
}
