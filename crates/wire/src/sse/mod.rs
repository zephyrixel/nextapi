//! Incremental text/event-stream framing. The protocol decoder owns terminal semantics.
use crate::{DecodeBudget, DecodeError};

#[derive(Default)]
pub struct FrameState {
    line: Vec<u8>,
    after_cr: bool,
    event: Option<String>,
    data: Option<String>,
    frame_bytes: usize,
    total: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Signal {
    Comment,
    Data {
        event: Option<String>,
        value: String,
    },
}

impl FrameState {
    /// An error ends the stream. Bound raw bytes before growing line or data storage.
    pub fn push(
        &mut self,
        bytes: &[u8],
        budget: &DecodeBudget,
    ) -> Result<Vec<Signal>, DecodeError> {
        if bytes.len() > budget.total_bytes.saturating_sub(self.total) {
            return Err(DecodeError::SizeLimit);
        }
        self.total += bytes.len();
        let mut signals = Vec::new();
        for &byte in bytes {
            if std::mem::take(&mut self.after_cr) && byte == b'\n' {
                continue;
            }
            if self.frame_bytes >= budget.event_bytes {
                return Err(DecodeError::SizeLimit);
            }
            self.frame_bytes += 1;
            if !matches!(byte, b'\n' | b'\r') {
                self.line.push(byte);
                continue;
            }
            self.after_cr = byte == b'\r';
            if let Some(signal) = self.end_line()? {
                if signals.len() >= budget.batch_events {
                    return Err(DecodeError::SizeLimit);
                }
                signals.push(signal);
            }
            self.line.clear();
        }
        Ok(signals)
    }

    fn end_line(&mut self) -> Result<Option<Signal>, DecodeError> {
        let line = std::str::from_utf8(&self.line).map_err(|_| DecodeError::Malformed)?;
        if line.is_empty() {
            self.frame_bytes = 0;
            let event = self.event.take();
            return Ok(self.data.take().map(|value| Signal::Data { event, value }));
        }
        if line.starts_with(':') {
            return Ok(Some(Signal::Comment));
        }
        let (field, raw) = line.split_once(':').unwrap_or((line, ""));
        let value = raw.strip_prefix(' ').unwrap_or(raw);
        match field {
            "event" => self.event = (!value.is_empty()).then(|| value.to_owned()),
            "data" => match &mut self.data {
                Some(data) => {
                    data.push('\n');
                    data.push_str(value);
                }
                None => self.data = Some(value.to_owned()),
            },
            _ => {}
        }
        Ok(None)
    }

    pub fn finish(&self) -> Result<(), DecodeError> {
        if self.line.is_empty() && self.data.is_none() && self.event.is_none() {
            Ok(())
        } else {
            Err(DecodeError::Truncated)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUDGET: DecodeBudget = DecodeBudget {
        total_bytes: 256 * 1024,
        event_bytes: 1024,
        batch_events: 32,
        depth: 8,
        tool_bytes: 128,
    };

    #[test]
    fn framing_is_independent_of_network_boundaries() {
        let input = ": ping\r\nevent: part\r\ndata: 你\rdata:  好\n\ndata:\n\ndata: [DONE]\r\n\r\n"
            .as_bytes();
        let expected = [
            Signal::Comment,
            Signal::Data {
                event: Some("part".into()),
                value: "你\n 好".into(),
            },
            Signal::Data {
                event: None,
                value: String::new(),
            },
            Signal::Data {
                event: None,
                value: "[DONE]".into(),
            },
        ];
        let check = |chunks: Vec<&[u8]>| {
            let mut stream = FrameState::default();
            let mut actual = vec![];
            for chunk in chunks {
                actual.extend(stream.push(chunk, &BUDGET).unwrap());
            }
            stream.finish().unwrap();
            assert_eq!(actual, expected);
        };
        check(input.chunks(1).collect());
        for i in 0..=input.len() {
            check(vec![&input[..i], &input[i..]]);
        }
    }

    #[test]
    fn invalid_truncated_and_over_budget() {
        let mut stream = FrameState::default();
        stream.push(b"data: [DONE]\n", &BUDGET).unwrap();
        assert!(matches!(stream.finish(), Err(DecodeError::Truncated)));
        assert!(matches!(
            FrameState::default().push(b"data: \xff\n", &BUDGET),
            Err(DecodeError::Malformed)
        ));
        for (bytes, limits) in [
            (
                &b"12345"[..],
                DecodeBudget {
                    event_bytes: 4,
                    ..BUDGET
                },
            ),
            (
                b":\n:\n",
                DecodeBudget {
                    batch_events: 1,
                    ..BUDGET
                },
            ),
            (
                b"\n\n\n",
                DecodeBudget {
                    total_bytes: 2,
                    ..BUDGET
                },
            ),
        ] {
            assert!(matches!(
                FrameState::default().push(bytes, &limits),
                Err(DecodeError::SizeLimit)
            ));
        }
    }
}
