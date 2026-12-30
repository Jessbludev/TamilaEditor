use crate::{buffers::{BufReader, BufWriter}, utils::{crc32, get_varint, put_varint, MAX_FIELD}, ProtoError, Result};
use std::collections::BTreeMap;
use tamila_b3::{Hash, Hasher};

pub const FLAG_REQUEST: u8 = 1;
pub const FLAG_RESPONSE: u8 = 2;
pub const FLAG_ERROR: u8 = 4;

/// Mensaje tipado con id estable y descripción de esquema (para detectar deriva entre peers).
pub trait Contract: Sized {
    const ID: u32;
    const NAME: &'static str;
    /// Descripción textual del layout, p. ej. `"Ping{nonce:u64}"`. Cambiarla = romper compatibilidad.
    const SCHEMA: &'static str;
    fn encode(&self, w: &mut BufWriter);
    fn decode(r: &mut BufReader<'_>) -> Result<Self>;

    fn fingerprint() -> Hash { tamila_b3::hash(Self::SCHEMA.as_bytes()) }
}

/// `[msg_id u32][flags u8][correlation u32][len varint][payload][crc32 u32]`, crc sobre todo lo anterior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    pub msg_id: u32,
    pub flags: u8,
    pub correlation: u32,
    pub payload: Vec<u8>,
}

impl Envelope {
    pub fn seal<C: Contract>(c: &C, flags: u8, correlation: u32) -> Self {
        let mut w = BufWriter::new();
        c.encode(&mut w);
        Self { msg_id: C::ID, flags, correlation, payload: w.into_vec() }
    }

    pub fn open<C: Contract>(&self) -> Result<C> {
        if self.msg_id != C::ID { return Err(ProtoError::UnexpectedMessage { expected: C::ID, got: self.msg_id }); }
        let mut r = BufReader::new(&self.payload);
        let v = C::decode(&mut r)?;
        r.finish()?;
        Ok(v)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.payload.len() + 20);
        out.extend_from_slice(&self.msg_id.to_le_bytes());
        out.push(self.flags);
        out.extend_from_slice(&self.correlation.to_le_bytes());
        put_varint(self.payload.len() as u64, &mut out);
        out.extend_from_slice(&self.payload);
        let crc = crc32(&out);
        out.extend_from_slice(&crc.to_le_bytes());
        out
    }

    pub fn from_bytes(b: &[u8]) -> Result<Self> {
        if b.len() < 4 + 1 + 4 + 1 + 4 { return Err(ProtoError::Truncated); }
        let (body, crc) = b.split_at(b.len() - 4);
        if crc32(body) != u32::from_le_bytes(crc.try_into().unwrap()) { return Err(ProtoError::Crc); }
        let msg_id = u32::from_le_bytes(body[0..4].try_into().unwrap());
        let flags = body[4];
        let correlation = u32::from_le_bytes(body[5..9].try_into().unwrap());
        let (len, n) = get_varint(&body[9..])?;
        let rest = &body[9 + n..];
        if len > MAX_FIELD as u64 { return Err(ProtoError::TooLarge(len as usize, MAX_FIELD)); }
        if rest.len() != len as usize {
            return Err(if rest.len() < len as usize { ProtoError::Truncated } else { ProtoError::TrailingBytes(rest.len() - len as usize) });
        }
        Ok(Self { msg_id, flags, correlation, payload: rest.to_vec() })
    }
}

/// Registro de contratos conocidos; su `digest()` identifica el conjunto exacto de esquemas.
#[derive(Default, Debug)]
pub struct Registry {
    items: BTreeMap<u32, (&'static str, Hash)>,
}

impl Registry {
    pub fn new() -> Self { Self::default() }
    /// Registra `C`. Devuelve `Err` si otro contrato ya usa el mismo id.
    pub fn register<C: Contract>(&mut self) -> std::result::Result<&mut Self, String> {
        if let Some((name, _)) = self.items.get(&C::ID) {
            return Err(format!("id {:#x} ya usado por {name}", C::ID));
        }
        self.items.insert(C::ID, (C::NAME, C::fingerprint()));
        Ok(self)
    }
    pub fn name_of(&self, id: u32) -> Option<&'static str> { self.items.get(&id).map(|x| x.0) }
    pub fn len(&self) -> usize { self.items.len() }
    pub fn is_empty(&self) -> bool { self.items.is_empty() }
    pub fn digest(&self) -> Hash {
        let mut h = Hasher::new_derive_key("tamila.proto.registry.v1");
        for (id, (_, fp)) in &self.items {
            h.update(&id.to_le_bytes());
            h.update(fp.as_bytes());
        }
        h.finalize()
    }
}
