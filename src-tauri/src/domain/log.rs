//! 近期输出。只在内存里保留固定数量，旧的内容会被挤掉并计数。
//!
//! 写入时只切分和截断，读取时才解码，因此输出再快也不会拖住读取管道的线程。

use std::collections::VecDeque;

use serde::Serialize;
use ts_rs::TS;

/// 两条流合计的上限，以先到者为准。
pub const MAX_LINES: usize = 2_000;
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
/// 单行上限。更长的部分直接丢掉。
pub const MAX_LINE: usize = 8 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum LogStream {
    Stdout,
    Stderr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    /// 从 1 开始连续编号。
    pub seq: u64,
    pub stream: LogStream,
    pub text: String,
    /// 原来的行更长，这里只有开头。
    pub cut: bool,
}

/// 从某个序号之后读到的一批输出。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LogBatch {
    pub lines: Vec<LogLine>,
    /// 还没有换行的输出，例如进度。下一批会整体替换它们。
    pub open: Vec<LogLine>,
    /// 这一批之前，因为来不及读取而被挤掉的行数。
    pub missed: u64,
    /// 下次从这个序号之后继续。
    pub last: u64,
    /// 后面还有已经收到的行。
    pub more: bool,
}

#[derive(Default)]
pub struct LogBuffer {
    lines: VecDeque<Stored>,
    bytes: usize,
    /// 收到过的完整行数，也是最后一行的序号。
    count: u64,
    open: [Pending; 2],
}

struct Stored {
    stream: LogStream,
    bytes: Box<[u8]>,
    cut: bool,
}

#[derive(Default)]
struct Pending {
    bytes: Vec<u8>,
    cut: bool,
    /// 刚收到回车。接着换行表示行结束，否则表示从行首重写。
    returned: bool,
}

impl LogBuffer {
    pub fn append(&mut self, stream: LogStream, mut chunk: &[u8]) {
        while let Some(end) = chunk.iter().position(|byte| *byte == b'\n') {
            self.open[stream as usize].extend(&chunk[..end]);
            self.end_line(stream);
            chunk = &chunk[end + 1..];
        }
        self.open[stream as usize].extend(chunk);
    }

    /// 流已经结束，最后一行即使没有换行也算完整。
    pub fn close(&mut self, stream: LogStream) {
        if !self.open[stream as usize].bytes.is_empty() {
            self.end_line(stream);
        }
    }

    fn end_line(&mut self, stream: LogStream) {
        let line = std::mem::take(&mut self.open[stream as usize]);
        self.bytes += line.bytes.len();
        self.count += 1;
        self.lines.push_back(Stored {
            stream,
            bytes: line.bytes.into_boxed_slice(),
            cut: line.cut,
        });
        while self.lines.len() > MAX_LINES || self.bytes > MAX_BYTES {
            let oldest = self.lines.pop_front().expect("超限时至少有一行");
            self.bytes -= oldest.bytes.len();
        }
    }

    /// 读取 `after` 之后的内容，合计约 `limit` 字节，至少一行。
    pub fn read(&self, after: u64, limit: usize) -> LogBatch {
        let dropped = self.count - self.lines.len() as u64;
        // 序号比现有的还大，说明不是这次运行的读取位置，从头开始。
        let after = if after > self.count { 0 } else { after };
        let start = after.max(dropped);
        let mut batch = LogBatch {
            missed: start - after,
            last: start,
            ..LogBatch::default()
        };
        let mut size = 0;
        for line in self.lines.iter().skip((start - dropped) as usize) {
            size += line.bytes.len() + 1;
            if size > limit && !batch.lines.is_empty() {
                break;
            }
            batch.last += 1;
            batch.lines.push(LogLine {
                seq: batch.last,
                stream: line.stream,
                text: readable(&line.bytes, line.cut),
                cut: line.cut,
            });
        }
        batch.more = batch.last < self.count;
        if !batch.more {
            for stream in [LogStream::Stdout, LogStream::Stderr] {
                let line = &self.open[stream as usize];
                let text = readable(&line.bytes, true);
                if !text.is_empty() {
                    batch.open.push(LogLine {
                        seq: self.count + 1,
                        stream,
                        text,
                        cut: line.cut,
                    });
                }
            }
        }
        batch
    }
}

impl Pending {
    fn extend(&mut self, piece: &[u8]) {
        for part in piece.split_inclusive(|byte| *byte == b'\r') {
            let (text, returned) = match part.split_last() {
                Some((b'\r', text)) => (text, true),
                _ => (part, false),
            };
            if self.returned && !text.is_empty() {
                self.bytes.clear();
                self.cut = false;
            }
            let room = MAX_LINE - self.bytes.len();
            self.bytes.extend_from_slice(&text[..text.len().min(room)]);
            self.cut |= text.len() > room;
            self.returned = returned || (self.returned && text.is_empty());
        }
    }
}

/// 解码并去掉终端控制序列，得到可以按纯文本显示的内容。
fn readable(bytes: &[u8], may_be_partial: bool) -> String {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.into(),
        Err(error) if may_be_partial && error.error_len().is_none() => {
            String::from_utf8_lossy(&bytes[..error.valid_up_to()])
        }
        // 中文 Windows 上的旧工具仍常输出 GBK。
        Err(_) => match encoding_rs::GB18030.decode(bytes) {
            (text, _, false) => text,
            _ => String::from_utf8_lossy(bytes),
        },
    };
    strip_controls(&text)
}

fn strip_controls(text: &str) -> String {
    const ESC: char = '\u{1b}';
    let mut clean = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ESC => match chars.next() {
                Some('[') => skip_csi(&mut chars),
                // 标题、超链接等字符串，以 BEL 或 ESC \ 结束。
                Some(']' | 'P' | 'X' | '^' | '_') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == ESC && chars.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                Some(' '..='/') => {
                    while chars.next_if(|c| matches!(c, ' '..='/')).is_some() {}
                    chars.next();
                }
                _ => {}
            },
            '\u{9b}' => skip_csi(&mut chars),
            '\t' => clean.push(c),
            c if c.is_control() => {}
            c => clean.push(c),
        }
    }
    clean
}

fn skip_csi(chars: &mut impl Iterator<Item = char>) {
    for c in chars {
        if matches!(c, '@'..='~') {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LogStream::{Stderr, Stdout};
    use super::*;

    fn texts(lines: &[LogLine]) -> Vec<&str> {
        lines.iter().map(|line| &line.text[..]).collect()
    }

    #[test]
    fn lines_survive_any_chunk_boundary() {
        let output = "第一行\r\n第二行\n\n没有换行".as_bytes();
        for size in 1..output.len() {
            let mut log = LogBuffer::default();
            for chunk in output.chunks(size) {
                log.append(Stdout, chunk);
            }
            let batch = log.read(0, usize::MAX);
            assert_eq!(texts(&batch.lines), ["第一行", "第二行", ""]);
            assert_eq!(texts(&batch.open), ["没有换行"]);
            log.close(Stdout);
            let batch = log.read(batch.last, usize::MAX);
            assert_eq!(texts(&batch.lines), ["没有换行"]);
            assert!(batch.open.is_empty());
            assert_eq!(batch.last, 4);
        }
    }

    #[test]
    fn two_streams_do_not_mix_within_a_line() {
        let mut log = LogBuffer::default();
        log.append(Stdout, b"out ");
        log.append(Stderr, b"err\nerr ");
        log.append(Stdout, b"done\n");
        let batch = log.read(0, usize::MAX);
        assert_eq!(texts(&batch.lines), ["err", "out done"]);
        assert_eq!(batch.lines[0].stream, Stderr);
        assert_eq!(texts(&batch.open), ["err "]);
    }

    #[test]
    fn a_progress_line_is_replaced_in_place() {
        let mut log = LogBuffer::default();
        for step in 0..=100 {
            log.append(Stdout, format!("\r{step}%").as_bytes());
        }
        assert_eq!(texts(&log.read(0, usize::MAX).open), ["100%"]);
        log.append(Stdout, b"\r");
        log.append(Stdout, b"\n");
        let batch = log.read(0, usize::MAX);
        assert_eq!(texts(&batch.lines), ["100%"]);
    }

    #[test]
    fn a_flood_is_bounded_and_counted() {
        let mut log = LogBuffer::default();
        for number in 0..MAX_LINES + 500 {
            log.append(Stdout, format!("{number}\n").as_bytes());
        }
        let batch = log.read(0, usize::MAX);
        assert_eq!(batch.lines.len(), MAX_LINES);
        assert_eq!(batch.missed, 500);
        assert_eq!(batch.lines[0].seq, 501);
        assert_eq!(batch.lines[0].text, "500");
        // 读得及时就不算遗漏。
        log.append(Stdout, b"next\n");
        assert_eq!(log.read(batch.last, usize::MAX).missed, 0);
        assert_eq!(
            log.read(batch.last + 100, usize::MAX).lines.len(),
            MAX_LINES
        );

        for _ in 0..MAX_BYTES / MAX_LINE + 10 {
            log.append(Stderr, &[b'x'; MAX_LINE]);
            log.append(Stderr, b"\n");
        }
        assert!(log.bytes <= MAX_BYTES);
        assert_eq!(log.lines.len(), MAX_BYTES / MAX_LINE);
    }

    #[test]
    fn an_endless_line_keeps_only_its_beginning() {
        let mut log = LogBuffer::default();
        for _ in 0..1_000 {
            log.append(Stdout, "长".repeat(1_000).as_bytes());
        }
        assert!(log.open[0].bytes.len() <= MAX_LINE);
        log.append(Stdout, b"\n");
        let line = &log.read(0, usize::MAX).lines[0];
        assert!(line.cut);
        assert_eq!(line.text, "长".repeat(MAX_LINE / 3));
        log.append(Stdout, b"short\n");
        assert!(!log.read(1, usize::MAX).lines[0].cut);
    }

    #[test]
    fn batches_continue_where_the_last_one_ended() {
        let mut log = LogBuffer::default();
        for number in 0..10 {
            log.append(Stdout, format!("line {number}\n").as_bytes());
        }
        log.append(Stdout, b"tail");
        let first = log.read(0, 20);
        assert_eq!(texts(&first.lines), ["line 0", "line 1"]);
        assert!(first.more && first.open.is_empty());
        let rest = log.read(first.last, usize::MAX);
        assert_eq!(rest.lines.len(), 8);
        assert!(!rest.more);
        assert_eq!(texts(&rest.open), ["tail"]);
        // 再大的一行也能取走，不会卡住。
        assert_eq!(log.read(0, 1).lines.len(), 1);
    }

    #[test]
    fn output_becomes_plain_text() {
        let plain = |bytes: &[u8]| readable(bytes, false);
        assert_eq!(plain(b"\x1b[1;32mok\x1b[0m\t1"), "ok\t1");
        assert_eq!(plain(b"\x1b]0;title\x07text"), "text");
        assert_eq!(plain(b"\x1b]8;;http://a\x1b\\link\x1b]8;;\x1b\\"), "link");
        assert_eq!(plain(b"a\x1b(Bb\x08\0\x7f"), "ab");
        assert_eq!(plain(b"cut \x1b[3"), "cut ");
        assert_eq!(plain(&[0xD1, 0xE9, 0xCA, 0xD5]), "验收");
        assert_eq!(plain(b"half \xff"), "half \u{fffd}");
        assert_eq!(readable(&"验收".as_bytes()[..4], true), "验");
    }
}
