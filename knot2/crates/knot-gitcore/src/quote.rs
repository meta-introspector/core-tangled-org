const PRINTABLE_ASCII: std::ops::Range<u8> = 0x20..0x7f;

fn needs_quoting(byte: u8) -> bool {
    !PRINTABLE_ASCII.contains(&byte) || matches!(byte, b'"' | b'\\')
}

pub fn quote_path(path: &str) -> String {
    match path.bytes().any(needs_quoting) {
        false => path.to_string(),
        true => {
            let mut quoted = path.bytes().fold(String::from("\""), |mut out, byte| {
                match byte {
                    b'\n' => out.push_str("\\n"),
                    b'\t' => out.push_str("\\t"),
                    b'"' => out.push_str("\\\""),
                    b'\\' => out.push_str("\\\\"),
                    other if !PRINTABLE_ASCII.contains(&other) => {
                        out.push_str(&format!("\\{other:03o}"))
                    }
                    other => out.push(other as char),
                }
                out
            });
            quoted.push('"');
            quoted
        }
    }
}
