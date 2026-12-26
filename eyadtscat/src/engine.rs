//! Talks to an OpenAI-style server on THIS machine: Sakmt `sk_serve`, or the
//! bundled colibri engine (`coli serve`).
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const MAX_REPLY: u64 = 1024 * 1024;

pub struct Engine {
    at: SocketAddr,
    key: Option<String>,
    /// The name the server gives its model; some servers require it back.
    model: Option<String>,
}

/// Longest one generation may take. Large models on small machines are slow.
const GENERATE_PATIENCE: Duration = Duration::from_secs(20 * 60);

impl Engine {
    /// Loopback only: prompts must not leave the device in clear text.
    pub fn local(addr: &str, key: Option<String>) -> Result<Self, String> {
        let at: SocketAddr = addr.parse().map_err(|_| "engine must be ip:port")?;
        if !at.ip().is_loopback() {
            return Err("engine must be on this machine (127.0.0.1)".into());
        }
        if key.as_deref().is_some_and(|k| k.contains(['\r', '\n'])) {
            return Err("bad API key".into());
        }
        Ok(Engine { at, key, model: None })
    }

    /// Fails early when the engine is not there or the key is wrong.
    pub fn check(&mut self) -> Result<(), String> {
        let list = self.send("GET /v1/models", "", Duration::from_secs(5))?;
        self.model = field(&list, "id");
        Ok(())
    }

    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    pub fn generate(&self, prompt: &str, max_tokens: u32) -> Result<String, String> {
        let model = self.model.as_ref().map_or(String::new(), |m| format!("\"model\":\"{}\",", escape(m)));
        let body = format!(
            "{{{model}\"messages\":[{{\"role\":\"user\",\"content\":\"{}\"}}],\"max_tokens\":{max_tokens},\"temperature\":0,\"stream\":false}}",
            escape(prompt)
        );
        let reply = self.send("POST /v1/chat/completions", &body, GENERATE_PATIENCE)?;
        content(&reply).ok_or_else(|| "no text in the engine reply".into())
    }

    /// One HTTP exchange; returns the body of a 200 reply.
    fn send(&self, what: &str, body: &str, patience: Duration) -> Result<String, String> {
        let auth = self.key.as_ref().map_or(String::new(), |k| format!("Authorization: Bearer {k}\r\n"));
        let request = format!(
            "{what} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\n{auth}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.at,
            body.len()
        );
        let io = |e: std::io::Error| format!("engine: {e}");
        let mut s = TcpStream::connect_timeout(&self.at, Duration::from_secs(3)).map_err(io)?;
        s.set_read_timeout(Some(patience)).map_err(io)?;
        s.write_all(request.as_bytes()).map_err(io)?;
        let mut reply = Vec::new();
        s.take(MAX_REPLY).read_to_end(&mut reply).map_err(io)?;
        let reply = String::from_utf8(reply).map_err(|_| "engine sent invalid text")?;
        let (head, body) = reply.split_once("\r\n\r\n").ok_or("engine sent no body")?;
        if !head.lines().next().unwrap_or("").contains(" 200") {
            return Err(format!("engine refused: {}", head.lines().next().unwrap_or("")));
        }
        Ok(body.to_string())
    }
}

fn escape(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '"' => "\\\"".into(),
            '\\' => "\\\\".into(),
            '\n' => "\\n".into(),
            c if (c as u32) < 32 => format!("\\u{:04x}", c as u32),
            c => c.to_string(),
        })
        .collect()
}

/// The first `"content": "..."` string in a JSON document.
pub fn content(json: &str) -> Option<String> {
    field(json, "content")
}

fn field(json: &str, name: &str) -> Option<String> {
    let rest = json.split_once(&format!("\"{name}\""))?.1.trim_start().strip_prefix(':')?;
    let mut it = rest.trim_start().strip_prefix('"')?.chars();
    let mut out = String::new();
    let hex = |it: &mut std::str::Chars| -> Option<u32> {
        (0..4).try_fold(0, |v, _| Some(v * 16 + it.next()?.to_digit(16)?))
    };
    loop {
        match it.next()? {
            '"' => return Some(out),
            '\\' => out.push(match it.next()? {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                'b' => '\u{8}',
                'f' => '\u{c}',
                'u' => {
                    let mut v = hex(&mut it)?;
                    if (0xD800..0xDC00).contains(&v) {
                        if (it.next()?, it.next()?) != ('\\', 'u') {
                            return None;
                        }
                        let low = hex(&mut it)?.checked_sub(0xDC00).filter(|l| *l < 0x400)?;
                        v = 0x10000 + ((v - 0xD800) << 10) + low;
                    }
                    char::from_u32(v)?
                }
                c => c,
            }),
            c => out.push(c),
        }
    }
}
