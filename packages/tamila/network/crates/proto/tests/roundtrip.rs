use tamila_proto::*;

#[derive(Debug, PartialEq, Clone)]
struct Ping { nonce: u64, tag: String }
impl Contract for Ping {
    const ID: u32 = 0x10;
    const NAME: &'static str = "Ping";
    const SCHEMA: &'static str = "Ping{nonce:u64,tag:str}";
    fn encode(&self, w: &mut BufWriter) { w.u64(self.nonce).str(&self.tag); }
    fn decode(r: &mut BufReader<'_>) -> Result<Self> { Ok(Ping { nonce: r.u64()?, tag: r.str_max(64)?.to_string() }) }
}
struct Pong;
impl Contract for Pong {
    const ID: u32 = 0x11;
    const NAME: &'static str = "Pong";
    const SCHEMA: &'static str = "Pong{}";
    fn encode(&self, _: &mut BufWriter) {}
    fn decode(_: &mut BufReader<'_>) -> Result<Self> { Ok(Pong) }
}
struct Clash;
impl Contract for Clash {
    const ID: u32 = 0x10;
    const NAME: &'static str = "Clash";
    const SCHEMA: &'static str = "Clash{}";
    fn encode(&self, _: &mut BufWriter) {}
    fn decode(_: &mut BufReader<'_>) -> Result<Self> { Ok(Clash) }
}

#[test]
fn envelope_roundtrip() {
    let p = Ping { nonce: 42, tag: "hola".into() };
    let env = Envelope::seal(&p, FLAG_REQUEST, 7);
    let back = Envelope::from_bytes(&env.to_bytes()).unwrap();
    assert_eq!(back, env);
    assert_eq!((back.flags, back.correlation), (FLAG_REQUEST, 7));
    assert_eq!(back.open::<Ping>().unwrap(), p);
}

#[test]
fn wrong_type_and_trailing_payload() {
    let env = Envelope::seal(&Ping { nonce: 1, tag: String::new() }, 0, 0);
    assert!(matches!(env.open::<Pong>(), Err(ProtoError::UnexpectedMessage { expected: 0x11, got: 0x10 })));
    let mut padded = env.clone();
    padded.payload.push(0);
    assert!(matches!(padded.open::<Ping>(), Err(ProtoError::TrailingBytes(1))));
}

#[test]
fn corruption_is_detected_at_every_byte() {
    let bytes = Envelope::seal(&Ping { nonce: 9, tag: "x".into() }, FLAG_RESPONSE, 3).to_bytes();
    for i in 0..bytes.len() {
        let mut b = bytes.clone();
        b[i] ^= 0x40;
        assert!(Envelope::from_bytes(&b).is_err(), "byte {i} corrupto no detectado");
    }
    for n in 0..bytes.len() { assert!(Envelope::from_bytes(&bytes[..n]).is_err(), "prefijo {n}"); }
}

#[test]
fn field_limits_enforced_by_contract() {
    let big = Ping { nonce: 0, tag: "x".repeat(65) };
    let env = Envelope::seal(&big, 0, 0);
    assert!(matches!(env.open::<Ping>(), Err(ProtoError::TooLarge(65, 64))));
}

#[test]
fn registry_digest_and_clashes() {
    let mut a = Registry::new();
    a.register::<Ping>().unwrap().register::<Pong>().unwrap();
    let mut b = Registry::new();
    b.register::<Pong>().unwrap().register::<Ping>().unwrap();
    assert_eq!(a.digest(), b.digest(), "independiente del orden de registro");
    let mut c = Registry::new();
    c.register::<Ping>().unwrap();
    assert_ne!(a.digest(), c.digest());
    assert!(a.register::<Clash>().is_err());
    assert_eq!(a.name_of(0x11), Some("Pong"));
}
