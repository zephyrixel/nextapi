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
pub struct Frame {
    pub event: Option<String>,
    pub value: String,
}

impl Frame {
    // Chat and Generate only accept unnamed data. A named service error may
    // still attest a refusal without being a valid completion.
    pub(crate) fn unnamed(self) -> Result<String, DecodeError> {
        if self.event.is_none() {
            Ok(self.value)
        } else if crate::safeguard::rejected(self.value.as_bytes()) {
            Err(DecodeError::Refused)
        } else {
            Err(DecodeError::EventOrder)
        }
    }
}

impl FrameState {
    /// Consume at most one event. The caller drains the remaining input before
    /// reading more, so no network chunk becomes an unbounded batch of frames.
    pub fn next(
        &mut self,
        bytes: &mut &[u8],
        budget: &DecodeBudget,
    ) -> Result<Option<Frame>, DecodeError> {
        while let Some((&byte, rest)) = bytes.split_first() {
            if self.total == budget.total_bytes {
                return Err(DecodeError::SizeLimit);
            }
            self.total += 1;
            *bytes = rest;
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
            let frame = self.end_line()?;
            self.line.clear();
            if frame.is_some() {
                return Ok(frame);
            }
        }
        Ok(None)
    }

    fn end_line(&mut self) -> Result<Option<Frame>, DecodeError> {
        let line = std::str::from_utf8(&self.line).map_err(|_| DecodeError::Malformed)?;
        let line = if self.total == self.line.len() + 1 {
            line.strip_prefix('\u{feff}').unwrap_or(line)
        } else {
            line
        };
        if line.is_empty() {
            self.frame_bytes = 0;
            let event = self.event.take();
            return Ok(self.data.take().map(|value| Frame { event, value }));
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
        tool_bytes: 128,
    };

    #[test]
    fn framing_is_independent_of_network_boundaries() {
        let input =
            "\u{feff}: ping\r\nevent: part\r\ndata: 你\rdata:  好\n\ndata:\n\ndata: [DONE]\r\n\r\n"
                .as_bytes();
        let expected = [
            Frame {
                event: Some("part".into()),
                value: "你\n 好".into(),
            },
            Frame {
                event: None,
                value: String::new(),
            },
            Frame {
                event: None,
                value: "[DONE]".into(),
            },
        ];
        let check = |chunks: Vec<&[u8]>| {
            let mut stream = FrameState::default();
            let mut actual = vec![];
            for mut chunk in chunks {
                while let Some(signal) = stream.next(&mut chunk, &BUDGET).unwrap() {
                    actual.push(signal);
                }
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
        stream.next(&mut &b"data: [DONE]\n"[..], &BUDGET).unwrap();
        assert!(matches!(stream.finish(), Err(DecodeError::Truncated)));
        assert!(matches!(
            FrameState::default().next(&mut &b"data: \xff\n"[..], &BUDGET),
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
                b"\n\n\n",
                DecodeBudget {
                    total_bytes: 2,
                    ..BUDGET
                },
            ),
        ] {
            assert!(matches!(
                FrameState::default().next(&mut &bytes[..], &limits),
                Err(DecodeError::SizeLimit)
            ));
        }
    }
}
