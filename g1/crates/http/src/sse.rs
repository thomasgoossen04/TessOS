//! Server-sent events (`text/event-stream`) read from any byte stream, one event at a time.

use std::io::{self, BufRead, BufReader, Read};

use crate::Error;

/// Largest event (all its lines together) an [`SseReader`] accepts.
pub const MAX_SSE_EVENT_BYTES: usize = 16 * 1024 * 1024;

/// One server-sent event. `data` joins the event's `data:` lines with `\n`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SseEvent {
    /// The `event:` field; empty for the default `message` type.
    pub event: String,
    pub data: String,
    pub id: Option<String>,
}

/// Reads server-sent events from a response body, such as a
/// [`ResponseReader`](crate::ResponseReader).
pub struct SseReader {
    reader: BufReader<Box<dyn Read + Send>>,
    line: Vec<u8>,
}

impl SseReader {
    pub fn new(reader: impl Read + Send + 'static) -> Self {
        Self {
            reader: BufReader::new(Box::new(reader)),
            line: Vec::new(),
        }
    }

    /// Returns the next event, or `None` when the stream ends. A partial event at the end of the
    /// stream is dropped, as the SSE specification says.
    pub fn next_event(&mut self) -> Result<Option<SseEvent>, Error> {
        let mut event = SseEvent::default();
        let mut has_data = false;
        let mut size = 0usize;
        loop {
            if !self.read_line()? {
                return Ok(None);
            }
            if self.line.is_empty() {
                if has_data {
                    return Ok(Some(event));
                }
                event = SseEvent::default();
                continue;
            }
            size += self.line.len();
            if size > MAX_SSE_EVENT_BYTES {
                return Err(Error::BodyTooLarge);
            }
            let line = std::str::from_utf8(&self.line)
                .map_err(|_| Error::malformed("server-sent event is not valid utf-8"))?;
            let (field, value) = match line.split_once(':') {
                Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
                None => (line, ""),
            };
            match field {
                "" => {}
                "data" => {
                    if has_data {
                        event.data.push('\n');
                    }
                    event.data.push_str(value);
                    has_data = true;
                }
                "event" => event.event = value.to_string(),
                "id" => event.id = Some(value.to_string()),
                _ => {}
            }
        }
    }

    fn read_line(&mut self) -> Result<bool, Error> {
        self.line.clear();
        let n = loop {
            match self.reader.read_until(b'\n', &mut self.line) {
                Ok(n) => break n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                    return Err(Error::ConnectionClosed);
                }
                Err(e) => return Err(Error::Io { source: e }),
            }
        };
        if n == 0 {
            return Ok(false);
        }
        if self.line.last() != Some(&b'\n') {
            return Ok(false);
        }
        self.line.pop();
        if self.line.last() == Some(&b'\r') {
            self.line.pop();
        }
        Ok(true)
    }
}

impl Iterator for SseReader {
    type Item = Result<SseEvent, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        self.next_event().transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::{SseEvent, SseReader};

    fn events(raw: &'static str) -> Vec<SseEvent> {
        SseReader::new(raw.as_bytes())
            .collect::<Result<_, _>>()
            .expect("events")
    }

    #[test]
    fn joins_data_lines_and_reads_fields() {
        let got =
            events("event: delta\r\nid: 7\r\ndata: a\r\ndata:b\r\n\r\n: comment\n\ndata: c\n\n");
        assert_eq!(
            got,
            vec![
                SseEvent {
                    event: "delta".into(),
                    data: "a\nb".into(),
                    id: Some("7".into()),
                },
                SseEvent {
                    event: String::new(),
                    data: "c".into(),
                    id: None,
                },
            ]
        );
    }

    #[test]
    fn drops_partial_event_at_end() {
        assert_eq!(events("data: done\n\ndata: cut"), events("data: done\n\n"));
        assert_eq!(events("data: done\n\ndata: cut\n").len(), 1);
    }

    #[test]
    fn keeps_value_after_only_one_space() {
        assert_eq!(events("data:  two\n\n")[0].data, " two");
    }
}
