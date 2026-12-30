//! BLAKE3 para Tamila: identidad por contenido e integridad.
mod b3_impl;
pub use b3_impl::{
    derive_key, hash, hash_file, hash_reader, keyed_hash, Hash, HashParseError, Hasher, HASH_LEN, KEY_LEN,
};
