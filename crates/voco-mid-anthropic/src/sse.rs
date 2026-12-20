pub(crate) struct SseParser {
    /// The longest line accepted, in bytes before its `\n`, counting any `\r`, and the longest event: its `data` values joined with `\n`.
    limit: usize,
    buf: Vec<u8>,
    scanned: usize,
    data: Vec<String>,
    data_len: usize,
    failed: bool,
    #[cfg(test)]
    work: usize,
}

impl SseParser {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            limit,
            buf: Vec::new(),
            scanned: 0,
            data: Vec::new(),
            data_len: 0,
            failed: false,
            #[cfg(test)]
            work: 0,
        }
    }

    /// Returns the events completed by `bytes`, in order. A line or an event
    /// over its limit ends the list with an error, and every later push
    /// returns nothing.
    pub(crate) fn push(&mut self, bytes: &[u8]) -> Vec<Result<String, String>> {
        let mut events = Vec::new();
        if self.failed {
            return events;
        }
        self.buf.extend_from_slice(bytes);
        let mut start = 0;
        while let Some(found) = self.buf[self.scanned..].iter().position(|&b| b == b'\n') {
            let end = self.scanned + found;
            #[cfg(test)]
            {
                self.work += found + 1;
            }
            self.scanned = end + 1;
            let line = start..end;
            start = end + 1;
            if let Err(message) = self.line(line, &mut events) {
                return self.fail(events, message);
            }
        }
        #[cfg(test)]
        {
            self.work += self.buf.len() - self.scanned;
        }
        self.scanned = self.buf.len();
        if start > 0 {
            #[cfg(test)]
            {
                self.work += self.buf.len() - start;
            }
            self.buf.drain(..start);
            self.scanned -= start;
        }
        if self.buf.len() > self.limit {
            return self.fail(events, self.line_too_long());
        }
        events
    }

    fn line(
        &mut self,
        range: std::ops::Range<usize>,
        events: &mut Vec<Result<String, String>>,
    ) -> Result<(), String> {
        if range.len() > self.limit {
            return Err(self.line_too_long());
        }
        let line = String::from_utf8_lossy(&self.buf[range]);
        let line = line.strip_suffix('\r').unwrap_or(&line);
        if line.is_empty() {
            if !self.data.is_empty() {
                events.push(Ok(self.data.join("\n")));
                self.data.clear();
                self.data_len = 0;
            }
        } else if let Some(value) = line.strip_prefix("data:") {
            let value = value.strip_prefix(' ').unwrap_or(value);
            let joiner = usize::from(!self.data.is_empty());
            self.data_len += joiner + value.len();
            if self.data_len > self.limit {
                return Err(format!("SSE event over {} bytes", self.limit));
            }
            self.data.push(value.to_owned());
        }
        Ok(())
    }

    fn line_too_long(&self) -> String {
        format!("SSE line over {} bytes", self.limit)
    }

    fn fail(
        &mut self,
        mut events: Vec<Result<String, String>>,
        message: String,
    ) -> Vec<Result<String, String>> {
        self.failed = true;
        self.buf = Vec::new();
        self.data = Vec::new();
        events.push(Err(message));
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DEFAULT_MAX_EVENT_BYTES;

    const LINE_LIMIT: usize = DEFAULT_MAX_EVENT_BYTES;
    const EVENT_LIMIT: usize = DEFAULT_MAX_EVENT_BYTES;

    impl Default for SseParser {
        fn default() -> Self {
            Self::new(DEFAULT_MAX_EVENT_BYTES)
        }
    }

    const CHUNK: usize = 4096;

    fn data_line(len: usize) -> Vec<u8> {
        let mut line = b"data: ".to_vec();
        line.resize(len, b'a');
        line
    }

    fn push_chunked(parser: &mut SseParser, bytes: &[u8]) -> Vec<Result<String, String>> {
        bytes
            .chunks(CHUNK)
            .flat_map(|chunk| parser.push(chunk))
            .collect()
    }

    fn payload_of(len: usize) -> String {
        "a".repeat(len - "data: ".len())
    }

    #[test]
    fn a_line_at_and_under_the_limit_passes_in_one_push_and_in_chunks() {
        for len in [LINE_LIMIT - 1, LINE_LIMIT] {
            let mut stream = data_line(len);
            stream.extend_from_slice(b"\n\n");
            assert_eq!(
                SseParser::default().push(&stream),
                [Ok(payload_of(len))],
                "{len}"
            );
            assert_eq!(
                push_chunked(&mut SseParser::default(), &stream),
                [Ok(payload_of(len))],
                "{len}"
            );
        }
    }

    #[test]
    fn a_carriage_return_counts_toward_the_line() {
        let mut stream = data_line(LINE_LIMIT - 1);
        stream.extend_from_slice(b"\r\n\r\n");
        assert_eq!(
            SseParser::default().push(&stream),
            [Ok(payload_of(LINE_LIMIT - 1))]
        );
        let mut stream = data_line(LINE_LIMIT);
        stream.extend_from_slice(b"\r\n\r\n");
        let out = SseParser::default().push(&stream);
        assert!(
            matches!(out.as_slice(), [Err(m)] if m.contains("SSE line")),
            "{out:?}"
        );
    }

    #[test]
    fn a_line_one_over_the_limit_fails_in_one_push_and_in_chunks() {
        let mut stream = data_line(LINE_LIMIT + 1);
        stream.extend_from_slice(b"\n\n");
        let whole = SseParser::default().push(&stream);
        assert!(
            matches!(whole.as_slice(), [Err(m)] if m.contains("SSE line")),
            "{whole:?}"
        );
        let chunked = push_chunked(&mut SseParser::default(), &stream);
        assert!(
            matches!(chunked.as_slice(), [Err(m)] if m.contains("SSE line")),
            "{chunked:?}"
        );
    }

    #[test]
    fn a_partial_line_at_the_limit_waits_for_its_newline() {
        let mut parser = SseParser::default();
        assert!(push_chunked(&mut parser, &data_line(LINE_LIMIT)).is_empty());
        assert_eq!(parser.push(b"\n\n"), [Ok(payload_of(LINE_LIMIT))]);
    }

    #[test]
    fn no_newline_fails_at_the_first_chunk_past_the_limit_and_stops_buffering() {
        let mut parser = SseParser::default();
        let chunk = [b'a'; CHUNK];
        let mut pushed = 0;
        loop {
            let out = parser.push(&chunk);
            pushed += CHUNK;
            if pushed <= LINE_LIMIT {
                assert!(out.is_empty(), "{pushed}");
                continue;
            }
            assert!(
                matches!(out.as_slice(), [Err(m)] if m.contains("SSE line")),
                "{out:?}"
            );
            break;
        }
        assert_eq!(pushed, LINE_LIMIT + CHUNK);
        assert_eq!(parser.buf.capacity(), 0);
        for _ in 0..4 {
            assert!(parser.push(&chunk).is_empty());
            assert!(parser.push(b"data: x\n\n").is_empty());
        }
        assert_eq!(parser.buf.capacity(), 0);
    }

    #[test]
    fn events_before_an_overflow_in_the_same_push_are_kept() {
        let mut stream = b"data: one\n\ndata: two\n\n".to_vec();
        stream.extend_from_slice(&data_line(LINE_LIMIT + 1));
        stream.extend_from_slice(b"\n\ndata: three\n\n");
        let out = SseParser::default().push(&stream);
        assert_eq!(out.len(), 3, "{out:?}");
        assert_eq!(out[..2], [Ok("one".to_owned()), Ok("two".to_owned())]);
        assert!(
            matches!(&out[2], Err(m) if m.contains("SSE line")),
            "{out:?}"
        );
    }

    fn event_of(len: usize) -> (Vec<u8>, String) {
        let half = len / 2;
        let first = "a".repeat(half);
        let second = "b".repeat(len - half - 1);
        let stream = format!("data: {first}\ndata: {second}\n\n").into_bytes();
        (stream, format!("{first}\n{second}"))
    }

    #[test]
    fn an_event_at_and_under_the_limit_passes() {
        for len in [EVENT_LIMIT - 1, EVENT_LIMIT] {
            let (stream, data) = event_of(len);
            assert_eq!(data.len(), len);
            assert_eq!(SseParser::default().push(&stream), [Ok(data.clone())]);
            assert_eq!(push_chunked(&mut SseParser::default(), &stream), [Ok(data)]);
        }
    }

    #[test]
    fn an_event_one_over_the_limit_fails() {
        let (stream, data) = event_of(EVENT_LIMIT + 1);
        assert_eq!(data.len(), EVENT_LIMIT + 1);
        let out = push_chunked(&mut SseParser::default(), &stream);
        assert!(
            matches!(out.as_slice(), [Err(m)] if m.contains("SSE event")),
            "{out:?}"
        );
    }

    #[test]
    fn endless_data_lines_without_a_blank_line_fail_at_the_event_limit() {
        let mut parser = SseParser::default();
        let line = b"data: 0123456789abcdef\n";
        let mut failed = None;
        for n in 0..(EVENT_LIMIT / 16 + 2) {
            let out = parser.push(line);
            if !out.is_empty() {
                failed = Some((n, out));
                break;
            }
        }
        let (n, out) = failed.expect("the event limit was never reached");
        assert!(
            matches!(out.as_slice(), [Err(m)] if m.contains("SSE event")),
            "{out:?}"
        );
        assert_eq!(n, (EVENT_LIMIT + 1) / 17);
    }

    #[test]
    fn work_is_linear_in_the_bytes_pushed() {
        let mut parser = SseParser::default();
        let mut total = 0;
        let mut events = 0;
        let mut stream = data_line(LINE_LIMIT);
        stream.extend_from_slice(b"\n\n");
        for _ in 0..4 {
            events += push_chunked(&mut parser, &stream).len();
            total += stream.len();
        }
        let small: Vec<u8> = b"data: {\"x\":1}\n\n".repeat(100_000);
        for chunk in small.chunks(CHUNK) {
            events += parser.push(chunk).len();
        }
        total += small.len();
        assert_eq!(events, 4 + 100_000);
        assert!(parser.work <= 2 * total, "{} > 2 * {total}", parser.work);
    }

    const SMALL: usize = 1000;

    fn is_err_containing(out: &[Result<String, String>], text: &str) -> bool {
        matches!(out, [Err(m)] if m.contains(text))
    }

    #[test]
    fn a_configured_line_cap_passes_at_the_cap_and_fails_one_over() {
        for len in [SMALL - 1, SMALL] {
            let mut stream = data_line(len);
            stream.extend_from_slice(b"\n\n");
            assert_eq!(
                SseParser::new(SMALL).push(&stream),
                [Ok(payload_of(len))],
                "{len}"
            );
        }
        let mut stream = data_line(SMALL + 1);
        stream.extend_from_slice(b"\n\n");
        let out = SseParser::new(SMALL).push(&stream);
        assert!(
            is_err_containing(&out, "SSE line over 1000 bytes"),
            "{out:?}"
        );
        let out = push_chunked(&mut SseParser::new(SMALL), &stream);
        assert!(
            is_err_containing(&out, "SSE line over 1000 bytes"),
            "{out:?}"
        );
    }

    #[test]
    fn a_configured_cap_ends_a_stream_with_no_newline() {
        let mut parser = SseParser::new(SMALL);
        assert!(parser.push(&[b'a'; SMALL]).is_empty());
        let out = parser.push(b"a");
        assert!(
            is_err_containing(&out, "SSE line over 1000 bytes"),
            "{out:?}"
        );
    }

    #[test]
    fn a_configured_event_cap_passes_at_the_cap_and_fails_one_over() {
        for len in [SMALL - 1, SMALL] {
            let (stream, data) = event_of(len);
            assert_eq!(SseParser::new(SMALL).push(&stream), [Ok(data)], "{len}");
        }
        let (stream, _) = event_of(SMALL + 1);
        let out = SseParser::new(SMALL).push(&stream);
        assert!(
            is_err_containing(&out, "SSE event over 1000 bytes"),
            "{out:?}"
        );
    }

    #[test]
    fn a_raised_cap_passes_a_two_mib_line_and_event() {
        let cap = 4 << 20;
        let mut stream = data_line(2 << 20);
        stream.extend_from_slice(b"\n\n");
        assert_eq!(
            push_chunked(&mut SseParser::new(cap), &stream),
            [Ok(payload_of(2 << 20))]
        );
        let (stream, data) = event_of(2 << 20);
        assert_eq!(push_chunked(&mut SseParser::new(cap), &stream), [Ok(data)]);
    }

    #[test]
    fn the_default_parser_keeps_the_one_mib_caps() {
        let mut stream = data_line(LINE_LIMIT);
        stream.extend_from_slice(b"\n\n");
        assert_eq!(
            SseParser::default().push(&stream),
            [Ok(payload_of(LINE_LIMIT))]
        );
        let mut stream = data_line(LINE_LIMIT + 1);
        stream.extend_from_slice(b"\n\n");
        let out = SseParser::default().push(&stream);
        assert!(
            is_err_containing(&out, "SSE line over 1048576 bytes"),
            "{out:?}"
        );
    }
}
