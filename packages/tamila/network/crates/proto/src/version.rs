use crate::{BufReader, BufWriter, ProtoError, Result};
use std::{fmt, str::FromStr};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Version {
    pub major: u16,
    pub minor: u16,
}
impl Version {
    pub const fn new(major: u16, minor: u16) -> Self { Self { major, minor } }
    pub fn encode(&self, w: &mut BufWriter) { w.u16(self.major).u16(self.minor); }
    pub fn decode(r: &mut BufReader<'_>) -> Result<Self> { Ok(Self { major: r.u16()?, minor: r.u16()? }) }
}
impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}.{}", self.major, self.minor) }
}
impl FromStr for Version {
    type Err = ProtoError;
    fn from_str(s: &str) -> Result<Self> {
        let bad = || ProtoError::BadVersion(s.to_string());
        let (a, b) = s.split_once('.').ok_or_else(bad)?;
        Ok(Version { major: a.parse().map_err(|_| bad())?, minor: b.parse().map_err(|_| bad())? })
    }
}

/// Rango inclusivo de versiones soportadas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VersionRange {
    pub min: Version,
    pub max: Version,
}
impl VersionRange {
    pub const fn new(min: Version, max: Version) -> Self { Self { min, max } }
    pub const fn exactly(v: Version) -> Self { Self { min: v, max: v } }
    pub fn contains(&self, v: Version) -> bool { self.min <= v && v <= self.max }
    pub fn encode(&self, w: &mut BufWriter) { self.min.encode(w); self.max.encode(w); }
    pub fn decode(r: &mut BufReader<'_>) -> Result<Self> {
        let (min, max) = (Version::decode(r)?, Version::decode(r)?);
        if min > max { return Err(ProtoError::BadVersion(format!("{min} > {max}"))); }
        Ok(Self { min, max })
    }
}

/// La versión más alta soportada por ambos, o `None` si los rangos no se intersecan.
pub fn negotiate(a: &VersionRange, b: &VersionRange) -> Option<Version> {
    let (lo, hi) = (a.min.max(b.min), a.max.min(b.max));
    (lo <= hi).then_some(hi)
}

#[cfg(test)]
mod tests {
    use super::*;
    const fn v(a: u16, b: u16) -> Version { Version::new(a, b) }
    #[test]
    fn negotiation() {
        let local = VersionRange::new(v(1, 0), v(1, 4));
        assert_eq!(negotiate(&local, &VersionRange::new(v(1, 2), v(2, 0))), Some(v(1, 4)));
        assert_eq!(negotiate(&local, &VersionRange::new(v(1, 0), v(1, 1))), Some(v(1, 1)));
        assert_eq!(negotiate(&local, &VersionRange::exactly(v(2, 0))), None);
    }
    #[test]
    fn parse_display_wire() {
        assert_eq!("1.12".parse::<Version>().unwrap(), v(1, 12));
        assert!("1".parse::<Version>().is_err() && "a.b".parse::<Version>().is_err());
        assert_eq!(v(3, 4).to_string(), "3.4");
        let mut w = BufWriter::new();
        VersionRange::new(v(1, 0), v(2, 1)).encode(&mut w);
        let b = w.into_vec();
        assert_eq!(VersionRange::decode(&mut BufReader::new(&b)).unwrap(), VersionRange::new(v(1, 0), v(2, 1)));
        let mut w = BufWriter::new();
        VersionRange::new(v(2, 0), v(1, 0)).encode(&mut w); // min > max: inválido
        assert!(VersionRange::decode(&mut BufReader::new(&w.into_vec())).is_err());
    }
}
