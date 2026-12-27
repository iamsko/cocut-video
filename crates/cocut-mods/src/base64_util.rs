//! Minimal, allocation-light, pure-Rust standard Base64 encoder/decoder for RGBA IPC frames.
//!
//! Kept internal to `cocut-mods` so the mod runtime adds zero extra external crates.

const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encode `bytes` to standard Base64 with `=` padding.
pub fn encode_base64(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut chunks = bytes.chunks_exact(3);
    for chunk in &mut chunks {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        push_sextet(&mut out, (n >> 18) & 0x3f);
        push_sextet(&mut out, (n >> 12) & 0x3f);
        push_sextet(&mut out, (n >> 6) & 0x3f);
        push_sextet(&mut out, n & 0x3f);
    }
    let rem = chunks.remainder();
    match rem.len() {
        1 => {
            let n = u32::from(rem[0]) << 16;
            push_sextet(&mut out, (n >> 18) & 0x3f);
            push_sextet(&mut out, (n >> 12) & 0x3f);
            out.push('=');
            out.push('=');
        }
        2 => {
            let n = (u32::from(rem[0]) << 16) | (u32::from(rem[1]) << 8);
            push_sextet(&mut out, (n >> 18) & 0x3f);
            push_sextet(&mut out, (n >> 12) & 0x3f);
            push_sextet(&mut out, (n >> 6) & 0x3f);
            out.push('=');
        }
        _ => {}
    }
    out
}

fn push_sextet(out: &mut String, idx: u32) {
    if let Some(&b) = TABLE.get(idx as usize) {
        out.push(char::from(b));
    }
}

fn decode_char(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Decode standard Base64 text (ignoring ASCII whitespace) into raw bytes.
pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let raw = input.as_bytes();
    let owned;
    let bytes: &[u8] = if raw.iter().any(u8::is_ascii_whitespace) {
        owned = raw.iter().copied().filter(|b| !b.is_ascii_whitespace()).collect::<Vec<u8>>();
        &owned
    } else {
        raw
    };
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if bytes.len() % 4 != 0 {
        return Err(format!("invalid base64 length {}", bytes.len()));
    }
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    for (idx, chunk) in bytes.chunks_exact(4).enumerate() {
        let is_last = (idx + 1) * 4 == bytes.len();
        let a = decode_char(chunk[0]).ok_or_else(|| "invalid base64 byte".to_string())?;
        let b = decode_char(chunk[1]).ok_or_else(|| "invalid base64 byte".to_string())?;
        let pad_c = chunk[2] == b'=';
        let pad_d = chunk[3] == b'=';
        if (pad_c || pad_d) && !is_last {
            return Err("unexpected base64 padding before end".into());
        }
        if pad_c && !pad_d {
            return Err("invalid base64 padding sequence".into());
        }
        out.push((a << 2) | (b >> 4));
        if !pad_c {
            let c = decode_char(chunk[2]).ok_or_else(|| "invalid base64 byte".to_string())?;
            out.push((b << 4) | (c >> 2));
            if !pad_d {
                let d = decode_char(chunk[3]).ok_or_else(|| "invalid base64 byte".to_string())?;
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}
