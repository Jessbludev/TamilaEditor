use tamila_b3::Hash;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProjectId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind { Created = 0, Modified = 1, Deleted = 2 }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluginState { Installed = 0, Enabled = 1, Disabled = 2, Failed = 3, Removed = 4 }

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel { Trace = 0, Debug = 1, Info = 2, Warn = 3, Error = 4 }

// ---- project (0x01xx)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenProject { pub path: String }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectOpened { pub id: ProjectId, pub name: String, pub asset_count: u32 }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloseProject { pub id: ProjectId }

// ---- asset (0x02xx)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetChanged { pub project: ProjectId, pub path: String, pub kind: ChangeKind, pub hash: Hash, pub size: u64 }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportAsset { pub project: ProjectId, pub source: String, pub dest: String }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetImported { pub project: ProjectId, pub dest: String, pub hash: Hash }

// ---- plugin (0x03xx)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPlugin { pub id: String, pub version: String }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginStateChanged { pub id: String, pub state: PluginState, pub detail: Option<String> }

// ---- diagnostics (0x04xx)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine { pub level: LogLevel, pub target: String, pub message: String, pub ts_ms: u64 }

// ---- generic (0x0Fxx)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ack;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure { pub code: u16, pub message: String }

pub mod codes {
    pub const BAD_REQUEST: u16 = 400;
    pub const NOT_FOUND: u16 = 404;
    pub const INTERNAL: u16 = 500;
}
