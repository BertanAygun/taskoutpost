//! In-memory runtime log buffer and the operator `/log` endpoint (ADR 16).

use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Mutex, MutexGuard},
};

use axum::{
    body::Body,
    extract::{Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use tokio::sync::watch;
use tracing_subscriber::fmt::MakeWriter;

use crate::{AppState, auth::hash, error::AppResult};

const MAX_LINES: usize = 10_000;
const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_LINE_BYTES: usize = 8 * 1024;
const DROPPED_NOTICE: &str = "-- earlier log lines were discarded from the buffer --";

/// Bounded buffer of formatted log lines, each numbered with a monotonically
/// increasing sequence number used as a polling cursor.
pub struct LogBuffer {
    inner: Mutex<Inner>,
    changed: watch::Sender<Signal>,
}

#[derive(Default)]
struct Inner {
    lines: VecDeque<(u64, String)>,
    bytes: usize,
    last: u64,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Signal {
    last: u64,
    closed: bool,
}

pub(crate) struct Batch {
    pub lines: Vec<String>,
    pub cursor: u64,
    pub dropped: bool,
}

impl LogBuffer {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::default(),
            changed: watch::Sender::new(Signal::default()),
        })
    }

    /// `MakeWriter` for a `tracing_subscriber::fmt` layer that records into this buffer.
    pub fn writer(self: &Arc<Self>) -> LogWriterFactory {
        LogWriterFactory(self.clone())
    }

    /// Ends every following `/log` stream so graceful shutdown is not blocked.
    pub fn close(&self) {
        self.changed.send_modify(|signal| signal.closed = true);
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // Logging must never panic; a poisoned buffer still holds valid lines.
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn push(&self, text: &str) {
        let last = {
            let mut inner = self.lock();
            for line in text.lines().filter(|line| !line.is_empty()) {
                let line = truncate(line);
                inner.last += 1;
                let sequence = inner.last;
                inner.bytes += line.len();
                inner.lines.push_back((sequence, line));
                while inner.lines.len() > MAX_LINES || inner.bytes > MAX_BYTES {
                    if let Some((_, old)) = inner.lines.pop_front() {
                        inner.bytes -= old.len();
                    }
                }
            }
            inner.last
        };
        self.changed.send_modify(|signal| signal.last = last);
    }

    /// Lines after `cursor`; `dropped` reports lines evicted before they were read.
    pub(crate) fn since(&self, cursor: u64) -> Batch {
        let inner = self.lock();
        // A cursor from before a restart is ahead of the new sequence; start over.
        let cursor = if cursor > inner.last { 0 } else { cursor };
        let first = inner.lines.front().map_or(inner.last + 1, |(seq, _)| *seq);
        Batch {
            dropped: cursor > 0 && cursor + 1 < first,
            lines: inner
                .lines
                .iter()
                .filter(|(sequence, _)| *sequence > cursor)
                .map(|(_, line)| line.clone())
                .collect(),
            cursor: inner.last,
        }
    }
}

fn truncate(line: &str) -> String {
    if line.len() <= MAX_LINE_BYTES {
        return line.to_owned();
    }
    let mut end = MAX_LINE_BYTES;
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    format!("{} [truncated]", &line[..end])
}

pub struct LogWriterFactory(Arc<LogBuffer>);

pub struct LogWriter {
    buffer: Arc<LogBuffer>,
    bytes: Vec<u8>,
}

impl<'a> MakeWriter<'a> for LogWriterFactory {
    type Writer = LogWriter;

    fn make_writer(&'a self) -> Self::Writer {
        LogWriter {
            buffer: self.0.clone(),
            bytes: Vec::new(),
        }
    }
}

impl io::Write for LogWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for LogWriter {
    fn drop(&mut self) {
        if !self.bytes.is_empty() {
            self.buffer.push(&String::from_utf8_lossy(&self.bytes));
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LogQuery {
    since: Option<u64>,
    #[serde(default)]
    follow: bool,
}

pub(crate) async fn read(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<LogQuery>,
) -> AppResult<Response> {
    let supplied = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    if supplied.is_none_or(|secret| hash(secret) != hash(&state.config.bootstrap_secret)) {
        tracing::warn!("Log access rejected: missing or incorrect bootstrap secret");
        return Ok((
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            "Authorization: Bearer <bootstrap secret> is required\n",
        )
            .into_response());
    }
    let logs = state.logs.clone();
    let batch = logs.since(query.since.unwrap_or(0));
    let cursor = HeaderValue::from(batch.cursor);
    let mut response = if query.follow {
        Body::from_stream(follow(logs, batch)).into_response()
    } else {
        render(&batch).into_response()
    };
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    headers.insert("x-log-cursor", cursor);
    if query.follow {
        // Reverse proxies such as nginx otherwise buffer the stream.
        headers.insert("x-accel-buffering", HeaderValue::from_static("no"));
    }
    Ok(response)
}

fn render(batch: &Batch) -> String {
    let mut text = String::new();
    if batch.dropped {
        text.push_str(DROPPED_NOTICE);
        text.push('\n');
    }
    for line in &batch.lines {
        text.push_str(line);
        text.push('\n');
    }
    text
}

fn follow(
    logs: Arc<LogBuffer>,
    first: Batch,
) -> impl futures_util::Stream<Item = Result<String, std::convert::Infallible>> {
    let receiver = logs.changed.subscribe();
    let cursor = first.cursor;
    futures_util::stream::unfold(
        (logs, receiver, cursor, Some(first)),
        |(logs, mut receiver, mut cursor, mut pending)| async move {
            loop {
                if let Some(batch) = pending.take()
                    && (!batch.lines.is_empty() || batch.dropped)
                {
                    let text = render(&batch);
                    return Some((Ok(text), (logs, receiver, cursor, None)));
                }
                // Mark the signal seen before reading so later lines always wake us.
                if receiver.borrow_and_update().closed {
                    return None;
                }
                let batch = logs.since(cursor);
                cursor = batch.cursor;
                if batch.lines.is_empty() && !batch.dropped {
                    receiver.changed().await.ok()?;
                } else {
                    pending = Some(batch);
                }
            }
        },
    )
}
#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn buffer_is_bounded_and_reports_discarded_lines() {
        let logs = LogBuffer::new();
        for index in 0..MAX_LINES + 5 {
            logs.push(&format!("line {index}\n"));
        }
        let batch = logs.since(0);
        assert_eq!(batch.lines.len(), MAX_LINES);
        assert_eq!(batch.lines[0], "line 5");
        assert!(!batch.dropped);
        let batch = logs.since(3);
        assert!(batch.dropped);
        assert!(render(&batch).starts_with(DROPPED_NOTICE));
        assert!(!logs.since(5).dropped);

        let logs = LogBuffer::new();
        let long = "é".repeat(MAX_LINE_BYTES);
        for _ in 0..(MAX_BYTES / MAX_LINE_BYTES) + 3 {
            logs.push(&long);
        }
        let batch = logs.since(0);
        assert!(
            batch
                .lines
                .iter()
                .all(|line| line.ends_with(" [truncated]"))
        );
        assert!(batch.lines.iter().map(String::len).sum::<usize>() <= MAX_BYTES);
    }

    #[test]
    fn writer_records_each_line_when_dropped() {
        let logs = LogBuffer::new();
        let mut writer = logs.writer().make_writer();
        writer.write_all(b"one\ntwo\n").expect("write");
        assert!(logs.since(0).lines.is_empty());
        drop(writer);
        assert_eq!(logs.since(0).lines, ["one", "two"]);
    }
}
