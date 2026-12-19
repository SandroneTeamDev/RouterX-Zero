//! Server-Sent Events parsing and serialization.

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
}

impl SseEvent {
    pub fn data(data: impl Into<String>) -> Self {
        Self {
            event: None,
            data: data.into(),
            id: None,
        }
    }

    pub fn named(event: impl Into<String>, data: impl Into<String>) -> Self {
        Self {
            event: Some(event.into()),
            data: data.into(),
            id: None,
        }
    }

    pub fn is_done(&self) -> bool {
        self.data.trim() == "[DONE]"
    }

    /// Serialize to the wire form (`event: x\ndata: y\n\n`).
    pub fn to_wire(&self) -> String {
        let mut s = String::new();
        if let Some(e) = &self.event {
            s.push_str("event: ");
            s.push_str(e);
            s.push('\n');
        }
        if let Some(id) = &self.id {
            s.push_str("id: ");
            s.push_str(id);
            s.push('\n');
        }
        for line in self.data.split('\n') {
            s.push_str("data: ");
            s.push_str(line);
            s.push('\n');
        }
        s.push('\n');
        s
    }
}

/// Incremental SSE parser: feed bytes, get complete events.
#[derive(Debug, Default)]
pub struct SseParser {
    buf: String,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Push a chunk of text; returns all events completed by this chunk.
    pub fn push(&mut self, chunk: &str) -> Vec<SseEvent> {
        self.buf.push_str(chunk);
        let mut out = Vec::new();
        loop {
            let sep = self.find_event_sep();
            let Some((idx, sep_len)) = sep else { break };
            let raw: String = self.buf[..idx].to_string();
            self.buf.drain(..idx + sep_len);
            if let Some(ev) = parse_block(&raw) {
                out.push(ev);
            }
        }
        out
    }

    fn find_event_sep(&self) -> Option<(usize, usize)> {
        let b = self.buf.as_bytes();
        let mut i = 0;
        while i + 1 < b.len() {
            if b[i] == b'\n' && b[i + 1] == b'\n' {
                return Some((i, 2));
            }
            if i + 3 < b.len()
                && b[i] == b'\r'
                && b[i + 1] == b'\n'
                && b[i + 2] == b'\r'
                && b[i + 3] == b'\n'
            {
                return Some((i, 4));
            }
            i += 1;
        }
        None
    }

    /// Flush any trailing event without a final blank line.
    pub fn finish(&mut self) -> Option<SseEvent> {
        if self.buf.trim().is_empty() {
            self.buf.clear();
            return None;
        }
        let raw = std::mem::take(&mut self.buf);
        parse_block(&raw)
    }
}

fn parse_block(raw: &str) -> Option<SseEvent> {
    let mut event = None;
    let mut id = None;
    let mut data_lines: Vec<&str> = Vec::new();
    for line in raw.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with(':') {
            continue;
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "event" => event = Some(value.to_string()),
            "data" => data_lines.push(value),
            "id" => id = Some(value.to_string()),
            _ => {}
        }
    }
    if data_lines.is_empty() && event.is_none() {
        return None;
    }
    Some(SseEvent {
        event,
        data: data_lines.join("\n"),
        id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_events_split_across_chunks() {
        let mut p = SseParser::new();
        assert!(p.push("data: {\"a\":").is_empty());
        let evs = p.push("1}\n\ndata: [DONE]\n\n");
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[0].data, "{\"a\":1}");
        assert!(evs[1].is_done());
    }

    #[test]
    fn parses_named_events_and_comments() {
        let mut p = SseParser::new();
        let evs = p.push(": keepalive\n\nevent: message_start\ndata: {}\n\n");
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].event.as_deref(), Some("message_start"));
        assert_eq!(evs[0].data, "{}");
    }

    #[test]
    fn multiline_data_joins_with_newline() {
        let mut p = SseParser::new();
        let evs = p.push("data: a\ndata: b\n\n");
        assert_eq!(evs[0].data, "a\nb");
    }

    #[test]
    fn to_wire_roundtrip() {
        let e = SseEvent::named("content_block_delta", "{\"x\":1}");
        let wire = e.to_wire();
        let mut p = SseParser::new();
        let evs = p.push(&wire);
        assert_eq!(evs, vec![e]);
    }

    #[test]
    fn finish_flushes_tail() {
        let mut p = SseParser::new();
        assert!(p.push("data: tail").is_empty());
        let ev = p.finish().unwrap();
        assert_eq!(ev.data, "tail");
    }
}
