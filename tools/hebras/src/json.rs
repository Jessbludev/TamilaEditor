//! DOM JSON mínimo, suficiente para glTF / VRM. Conserva el orden de las claves.

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn object() -> Self {
        Json::Obj(Vec::new())
    }
    pub fn array() -> Self {
        Json::Arr(Vec::new())
    }

    pub fn as_object(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Obj(o) => Some(o),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Json>> {
        match self {
            Json::Arr(a) => Some(a),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Int(i) => Some(*i as f64),
            Json::Float(f) => Some(*f),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Int(i) => Some(*i),
            Json::Float(f) if f.fract() == 0.0 && *f >= i64::MIN as f64 && *f <= i64::MAX as f64 => {
                Some(*f as i64)
            }
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        let obj = self.as_object()?;
        obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn get_mut(&mut self, key: &str) -> Option<&mut Json> {
        match self {
            Json::Obj(o) => o.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn insert(&mut self, key: &str, value: Json) {
        if let Json::Obj(o) = self {
            if let Some((_, slot)) = o.iter_mut().find(|(k, _)| k == key) {
                *slot = value;
            } else {
                o.push((key.to_string(), value));
            }
        }
    }

    pub fn push(&mut self, value: Json) {
        if let Json::Arr(a) = self {
            a.push(value);
        }
    }

    pub fn ensure_array(&mut self, key: &str) -> &mut Vec<Json> {
        if self.get(key).is_none() {
            self.insert(key, Json::array());
        }
        self.get_mut(key).and_then(|v| v.as_array_mut()).unwrap()
    }

    pub fn pointer(&self, path: &[&str]) -> Option<&Json> {
        let mut cur = self;
        for p in path {
            cur = if let Ok(i) = p.parse::<usize>() {
                cur.as_array()?.get(i)?
            } else {
                cur.get(p)?
            };
        }
        Some(cur)
    }
}

pub fn parse(input: &str) -> Result<Json, String> {
    let b = input.as_bytes();
    let mut i = 0;
    skip(b, &mut i);
    let v = parse_value(b, &mut i)?;
    skip(b, &mut i);
    if i != b.len() {
        return Err(format!("basura tras el JSON en el byte {i}"));
    }
    Ok(v)
}

fn parse_value(b: &[u8], i: &mut usize) -> Result<Json, String> {
    skip(b, i);
    if *i >= b.len() {
        return Err("JSON truncado".into());
    }
    match b[*i] {
        b'n' => {
            expect(b, i, b"null")?;
            Ok(Json::Null)
        }
        b't' => {
            expect(b, i, b"true")?;
            Ok(Json::Bool(true))
        }
        b'f' => {
            expect(b, i, b"false")?;
            Ok(Json::Bool(false))
        }
        b'"' => Ok(Json::Str(parse_string(b, i)?)),
        b'[' => parse_array(b, i),
        b'{' => parse_object(b, i),
        b'-' | b'0'..=b'9' => parse_number(b, i),
        c => Err(format!("carácter inesperado {}", c as char)),
    }
}

fn parse_array(b: &[u8], i: &mut usize) -> Result<Json, String> {
    *i += 1;
    let mut arr = Vec::new();
    skip(b, i);
    if peek(b, i) == Some(b']') {
        *i += 1;
        return Ok(Json::Arr(arr));
    }
    loop {
        arr.push(parse_value(b, i)?);
        skip(b, i);
        match peek(b, i) {
            Some(b',') => {
                *i += 1;
            }
            Some(b']') => {
                *i += 1;
                break;
            }
            _ => return Err("array sin cierre".into()),
        }
    }
    Ok(Json::Arr(arr))
}

fn parse_object(b: &[u8], i: &mut usize) -> Result<Json, String> {
    *i += 1;
    let mut obj = Vec::new();
    skip(b, i);
    if peek(b, i) == Some(b'}') {
        *i += 1;
        return Ok(Json::Obj(obj));
    }
    loop {
        skip(b, i);
        if peek(b, i) != Some(b'"') {
            return Err("clave de objeto sin comillas".into());
        }
        let key = parse_string(b, i)?;
        skip(b, i);
        if peek(b, i) != Some(b':') {
            return Err("falta ':'".into());
        }
        *i += 1;
        let val = parse_value(b, i)?;
        obj.push((key, val));
        skip(b, i);
        match peek(b, i) {
            Some(b',') => {
                *i += 1;
            }
            Some(b'}') => {
                *i += 1;
                break;
            }
            _ => return Err("objeto sin cierre".into()),
        }
    }
    Ok(Json::Obj(obj))
}

fn parse_string(b: &[u8], i: &mut usize) -> Result<String, String> {
    *i += 1;
    let mut raw = Vec::new();
    while *i < b.len() {
        let c = b[*i];
        if c == b'"' {
            *i += 1;
            return String::from_utf8(raw).map_err(|e| e.to_string());
        }
        if c == b'\\' {
            *i += 1;
            if *i >= b.len() {
                return Err("escape truncado".into());
            }
            let e = b[*i];
            *i += 1;
            let ch = match e {
                b'"' => '"',
                b'\\' => '\\',
                b'/' => '/',
                b'b' => '\u{0008}',
                b'f' => '\u{000c}',
                b'n' => '\n',
                b'r' => '\r',
                b't' => '\t',
                b'u' => {
                    let cp = hex4(b, i)?;
                    if (0xD800..=0xDBFF).contains(&cp) {
                        if b.get(*i) == Some(&b'\\') && b.get(*i + 1) == Some(&b'u') {
                            *i += 2;
                            let lo = hex4(b, i)?;
                            let u = 0x10000 + (((cp as u32 - 0xD800) << 10) | (lo as u32 - 0xDC00));
                            char::from_u32(u).unwrap_or('\u{FFFD}')
                        } else {
                            '\u{FFFD}'
                        }
                    } else {
                        char::from_u32(cp as u32).unwrap_or('\u{FFFD}')
                    }
                }
                _ => return Err("escape desconocido".into()),
            };
            raw.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
        } else {
            raw.push(c);
            *i += 1;
        }
    }
    Err("string sin cierre".into())
}

fn hex4(b: &[u8], i: &mut usize) -> Result<u16, String> {
    if *i + 4 > b.len() {
        return Err("\\u truncado".into());
    }
    let mut v = 0u16;
    for _ in 0..4 {
        v <<= 4;
        v |= match b[*i] {
            c @ b'0'..=b'9' => (c - b'0') as u16,
            c @ b'a'..=b'f' => (c - b'a' + 10) as u16,
            c @ b'A'..=b'F' => (c - b'A' + 10) as u16,
            _ => return Err("hex inválido".into()),
        };
        *i += 1;
    }
    Ok(v)
}

fn parse_number(b: &[u8], i: &mut usize) -> Result<Json, String> {
    let start = *i;
    if b[*i] == b'-' {
        *i += 1;
    }
    while *i < b.len() && b[*i].is_ascii_digit() {
        *i += 1;
    }
    let mut float = false;
    if *i < b.len() && b[*i] == b'.' {
        float = true;
        *i += 1;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
    }
    if *i < b.len() && (b[*i] == b'e' || b[*i] == b'E') {
        float = true;
        *i += 1;
        if *i < b.len() && (b[*i] == b'+' || b[*i] == b'-') {
            *i += 1;
        }
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
    }
    let text = std::str::from_utf8(&b[start..*i]).unwrap();
    if float {
        text.parse::<f64>()
            .map(Json::Float)
            .map_err(|_| format!("número {text}"))
    } else {
        text.parse::<i64>()
            .map(Json::Int)
            .map_err(|_| format!("entero {text}"))
    }
}

fn skip(b: &[u8], i: &mut usize) {
    while *i < b.len() && b[*i].is_ascii_whitespace() {
        *i += 1;
    }
}
fn peek(b: &[u8], i: &usize) -> Option<u8> {
    b.get(*i).copied()
}
fn expect(b: &[u8], i: &mut usize, lit: &[u8]) -> Result<(), String> {
    if b.get(*i..*i + lit.len()) == Some(lit) {
        *i += lit.len();
        Ok(())
    } else {
        Err(format!("se esperaba {}", String::from_utf8_lossy(lit)))
    }
}

pub fn to_string(v: &Json) -> String {
    let mut s = String::new();
    write_json(&mut s, v);
    s
}

fn write_json(s: &mut String, v: &Json) {
    match v {
        Json::Null => s.push_str("null"),
        Json::Bool(true) => s.push_str("true"),
        Json::Bool(false) => s.push_str("false"),
        Json::Int(i) => s.push_str(&i.to_string()),
        Json::Float(f) => {
            if f.is_finite() {
                let t = format!("{}", f);
                if !t.contains('.') && !t.contains('e') && !t.contains('E') {
                    s.push_str(&t);
                    s.push_str(".0");
                } else {
                    s.push_str(&t);
                }
            } else {
                s.push_str("0.0");
            }
        }
        Json::Str(t) => write_str(s, t),
        Json::Arr(a) => {
            s.push('[');
            for (i, v) in a.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                write_json(s, v);
            }
            s.push(']');
        }
        Json::Obj(o) => {
            s.push('{');
            for (i, (k, v)) in o.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                write_str(s, k);
                s.push(':');
                write_json(s, v);
            }
            s.push('}');
        }
    }
}

fn write_str(s: &mut String, t: &str) {
    s.push('"');
    for c in t.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\t' => s.push_str("\\t"),
            c if (c as u32) < 0x20 => s.push_str(&format!("\\u{:04x}", c as u32)),
            c => s.push(c),
        }
    }
    s.push('"');
}

pub fn num_i(v: i64) -> Json {
    Json::Int(v)
}
pub fn num_f(v: f64) -> Json {
    if v.is_finite() && v.fract() == 0.0 && (-9.0e15..9.0e15).contains(&v) {
        Json::Int(v as i64)
    } else {
        Json::Float(v)
    }
}
pub fn str_j(s: &str) -> Json {
    Json::Str(s.to_string())
}
