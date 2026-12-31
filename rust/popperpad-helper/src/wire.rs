//! What parent and child say to each other: a length of four bytes, one line of JSON as in the commons, and after that
//! an answer, if there is one, as `popperpad_kernels` writes answers. Those may hold negative numbers and lines may not.
//!
//! The parent reads all of it as if a stranger had written it.

use crate::lock::Guard;
use popperpad_commons::page::MAX_PAGE;
use popperpad_commons::value::{bad, decode, encode, text, uint, Bounds, Fields, MAX_INT};
use popperpad_commons::{object, Json, Result};
use popperpad_kernels::{read_answer, write_answer, MAX_ANSWER};

/// Room for the names and numbers around the settings and answers.
const AROUND: usize = 1_024;
/// The settings of a job are at most a page, and it may start from an answer.
pub const MAX_JOB: usize = MAX_PAGE + MAX_ANSWER + AROUND;
/// One answer.
pub const MAX_SAID: usize = MAX_ANSWER + AROUND;
/// Answers nest up to 64 levels and pages less. Any thread has the stack for that.
const MAX_DEPTH: usize = 66;
/// A sentence for a person, not a report.
const MAX_WORDS: usize = 200;

/// Why a child ends by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Close {
    /// Nothing more to do.
    Over,
    /// The time it may use is used up.
    Time,
    /// The problem refuses these settings, in its own words.
    Refused(String),
    /// The search broke or made something too large to send.
    Broke,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// The first message: what really holds this child.
    Ready(Vec<Guard>),
    Progress {
        done: u64,
        total: u64,
    },
    Answer {
        done: u64,
        total: u64,
        score: u64,
        /// As `write_answer` wrote it, and once it was heard, as `read_answer` accepts it.
        answer: Vec<u8>,
    },
    End(Close),
}

/// A frame is refused before any memory is set aside for it.
#[derive(Default)]
pub struct Reader(Vec<u8>);

impl Reader {
    pub fn push(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    /// The next whole value, or `None` until more bytes arrive.
    pub fn next(&mut self, most: usize) -> Result<Option<Vec<u8>>> {
        let Some((head, rest)) = self.0.split_first_chunk::<4>() else {
            return Ok(None);
        };
        let size = usize::try_from(u32::from_be_bytes(*head)).unwrap_or(usize::MAX);
        if size > most {
            return bad("a message is longer than any message may be");
        }
        if rest.len() < size {
            return Ok(None);
        }
        let value = rest[..size].to_vec();
        self.0.drain(..4 + size);
        Ok(Some(value))
    }

    /// What came after the last whole value.
    pub fn rest(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.0)
    }
}

/// `most` is what the other side accepts.
pub fn frame(line: &Json, answer: &[u8], most: usize) -> Result<Vec<u8>> {
    let body = [encode(line)?.as_slice(), answer].concat();
    match u32::try_from(body.len()) {
        Ok(size) if body.len() <= most => Ok([&size.to_be_bytes(), body.as_slice()].concat()),
        _ => bad("too large to send"),
    }
}

/// The line, and the bytes of the answer after it.
fn open(raw: &[u8], most: usize) -> Result<(Json, &[u8])> {
    if raw.len() > most {
        return bad("too large");
    }
    // The parser needs more of the stack of its thread for every level, so they are counted before it starts.
    let (mut depth, mut quoted, mut escaped) = (0_usize, false, false);
    for byte in raw {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'[' | b'{' if !quoted => depth += 1,
            b']' | b'}' if !quoted => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth > MAX_DEPTH {
            return bad("nested too deeply");
        }
    }
    let bounds = Bounds {
        bytes: most,
        depth: MAX_DEPTH,
        nodes: most,
    };
    // A line feed within a text is written as an escape, so the first one ends the line.
    let end = raw.iter().position(|byte| *byte == b'\n');
    let (line, answer) = raw.split_at(end.map_or(raw.len(), |end| end + 1));
    Ok((decode(line, bounds)?, answer))
}

pub fn say(said: &Said) -> Result<Vec<u8>> {
    let mut after = &[][..];
    let line = match said {
        Said::Ready(guards) => {
            let names: Vec<&str> = guards.iter().map(|guard| guard.name()).collect();
            object! {"kind" => "ready", "guards" => names}
        }
        Said::Progress { done, total } => {
            object! {"kind" => "progress", "done" => *done, "total" => *total}
        }
        Said::Answer {
            done,
            total,
            score,
            answer,
        } => {
            after = answer;
            object! {"kind" => "answer", "done" => *done, "total" => *total, "score" => *score}
        }
        Said::End(close) => {
            let (why, words) = match close {
                Close::Over => ("over", ""),
                Close::Time => ("time", ""),
                Close::Broke => ("broke", ""),
                Close::Refused(words) => ("refused", words.as_str()),
            };
            object! {"kind" => "end", "why" => why, "words" => words}
        }
    };
    frame(&line, after, MAX_SAID)
}

pub fn heard(raw: &[u8]) -> Result<Said> {
    let (line, after) = open(raw, MAX_SAID)?;
    let of = |names: &[&str]| Fields::of(&line, names, "message");
    let kind = line.get("kind").and_then(Json::as_str);
    if kind != Some("answer") && !after.is_empty() {
        return bad("more than was announced");
    }
    match kind {
        Some("ready") => {
            let fields = of(&["kind", "guards"])?;
            let names = fields.list("guards")?;
            if names.len() > Guard::ALL.len() {
                return bad("too many names");
            }
            let guard = |name: &Json| match name.as_str().and_then(Guard::of) {
                Some(guard) => Ok(guard),
                None => bad("an unknown name"),
            };
            Ok(Said::Ready(names.iter().map(guard).collect::<Result<_>>()?))
        }
        Some("progress") => {
            let fields = of(&["kind", "done", "total"])?;
            Ok(Said::Progress {
                done: fields.uint("done")?,
                total: fields.uint("total")?,
            })
        }
        Some("answer") => {
            let fields = of(&["kind", "done", "total", "score"])?;
            read_answer(after)?;
            Ok(Said::Answer {
                done: fields.uint("done")?,
                total: fields.uint("total")?,
                score: fields.uint("score")?,
                answer: after.to_vec(),
            })
        }
        Some("end") => {
            let fields = of(&["kind", "why", "words"])?;
            let words = text(fields.at("words"), 0, MAX_WORDS)?;
            match fields.at("why").as_str() {
                Some("over") => Ok(Said::End(Close::Over)),
                Some("time") => Ok(Said::End(Close::Time)),
                Some("broke") => Ok(Said::End(Close::Broke)),
                Some("refused") => Ok(Said::End(Close::Refused(words))),
                _ => bad("an unknown end"),
            }
        }
        _ => bad("an unknown message"),
    }
}

/// Words that [`heard`] accepts, whatever they were.
pub fn plain(words: &str) -> String {
    let kept = words.chars().map(|c| if c.is_control() { ' ' } else { c });
    kept.take(MAX_WORDS).collect()
}

/// What the child needs to know about a job. The seed is text because it may be larger than any number in JSON here.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    pub family: String,
    pub params: Json,
    pub shard: Option<u64>,
    pub start: Option<Json>,
    pub seed: u64,
}

pub fn order(order: &Order) -> Result<Vec<u8>> {
    let line = object! {
        "family" => order.family.as_str(), "params" => order.params.clone(), "shard" => order.shard,
        "seed" => order.seed.to_string(),
    };
    let start = order.start.as_ref().map(write_answer).transpose()?;
    frame(&line, &start.unwrap_or_default(), MAX_JOB)
}

pub fn ordered(raw: &[u8]) -> Result<Order> {
    let (line, start) = open(raw, MAX_JOB)?;
    let fields = Fields::of(&line, &["family", "params", "shard", "seed"], "job")?;
    let Ok(seed) = fields.text("seed", 1, 20)?.parse() else {
        return bad("the seed is no number");
    };
    let shard = match fields.at("shard") {
        Json::Null => None,
        number => Some(uint(number, MAX_INT)?),
    };
    let start = (!start.is_empty())
        .then(|| read_answer(start))
        .transpose()?;
    Ok(Order {
        family: fields.text("family", 1, 40)?,
        params: fields.at("params").clone(),
        shard,
        start,
        seed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(said: &Said) -> Vec<u8> {
        say(said).unwrap()[4..].to_vec()
    }

    #[test]
    fn everything_that_is_said_is_heard() {
        let least = -i64::try_from(MAX_INT).unwrap();
        let answer = vec![
            Json::Null,
            object! {"a" => "[{\"\\\n"},
            Json::from(-1),
            Json::from(least),
        ];
        let answer = write_answer(&Json::from(answer)).unwrap();
        for said in [
            Said::Ready(Vec::new()),
            Said::Ready(Guard::ALL.to_vec()),
            Said::Progress {
                done: 0,
                total: MAX_INT,
            },
            Said::Answer {
                done: 1,
                total: 2,
                score: 3,
                answer,
            },
            Said::End(Close::Over),
            Said::End(Close::Time),
            Said::End(Close::Broke),
            Said::End(Close::Refused(plain("no\u{0}\n\u{200b}\u{85}way"))),
            Said::End(Close::Refused(plain(&"ü".repeat(500)))),
        ] {
            assert_eq!(heard(&body(&said)), Ok(said));
        }
        // A number that does not fit is refused by the child, before it is sent.
        assert!(say(&Said::Progress {
            done: 0,
            total: MAX_INT + 1
        })
        .is_err());
    }

    #[test]
    fn an_order_arrives_as_it_was_given() {
        let plain = Order {
            family: "golomb".into(),
            params: object! {"marks" => 7_u64},
            shard: None,
            start: None,
            seed: 0,
        };
        let full = Order {
            shard: Some(MAX_INT),
            start: Some(Json::from(vec![
                Json::from(-1),
                Json::Null,
                Json::from("\n"),
            ])),
            seed: u64::MAX,
            ..plain.clone()
        };
        for given in [plain.clone(), full] {
            assert_eq!(ordered(&order(&given).unwrap()[4..]), Ok(given));
        }
        let large = Order {
            params: Json::from("x".repeat(MAX_JOB)),
            ..plain
        };
        assert!(order(&large).is_err());
    }

    #[test]
    fn a_reader_puts_pieces_together_and_refuses_lies_at_once() {
        let words: Vec<Vec<u8>> = [&b"one\n"[..], b"", b"three\n"].map(<[u8]>::to_vec).into();
        let whole: Vec<u8> = words
            .iter()
            .flat_map(|word| [&(word.len() as u32).to_be_bytes(), word.as_slice()].concat())
            .collect();
        for size in 1..=whole.len() {
            let (mut reader, mut seen) = (Reader::default(), Vec::new());
            for piece in whole.chunks(size) {
                reader.push(piece);
                while let Some(word) = reader.next(6).unwrap() {
                    seen.push(word);
                }
            }
            assert_eq!(seen, words);
            assert!(reader.rest().is_empty());
        }
        let mut reader = Reader::default();
        reader.push(&7_u32.to_be_bytes());
        assert!(reader.next(6).is_err(), "before the seven bytes arrive");
        reader.push(b"xy");
        assert_eq!(reader.rest(), [&7_u32.to_be_bytes()[..], b"xy"].concat());
        assert_eq!(reader.next(6), Ok(None));
    }

    #[test]
    fn nothing_but_known_messages_is_heard() {
        for raw in [
            "",
            "\n",
            "null\n",
            "[]\n",
            "{}\n",
            "{\"kind\":\"ready\"}\n",
            "{\"guards\":[\"wings\"],\"kind\":\"ready\"}\n",
            "{\"guards\":[1],\"kind\":\"ready\"}\n",
            "{\"done\":1,\"kind\":\"progress\"}\n",
            "{\"done\":-1,\"kind\":\"progress\",\"total\":1}\n",
            "{\"done\":1.0,\"kind\":\"progress\",\"total\":1}\n",
            "{\"done\":1,\"kind\":\"progress\",\"more\":0,\"total\":1}\n",
            "{\"done\":1,\"kind\":\"progress\",\"total\":9007199254740992}\n",
            // Not in the one encoding.
            "{\"done\":1, \"kind\":\"progress\",\"total\":1}\n",
            "{\"done\":1,\"kind\":\"progress\",\"total\":1}",
            // With the wrong things after the line.
            "{\"done\":1,\"kind\":\"progress\",\"total\":1}\n1\n",
            "{\"done\":1,\"kind\":\"answer\",\"score\":1,\"total\":1}\n",
            "{\"done\":1,\"kind\":\"answer\",\"score\":1,\"total\":1}\n1",
            "{\"done\":1,\"kind\":\"answer\",\"score\":1,\"total\":1}\n1\n1\n",
            "{\"done\":1,\"kind\":\"answer\",\"score\":1,\"total\":1}\n0.5\n",
            "{\"done\":1,\"kind\":\"answer\",\"score\":1,\"total\":1}\n-0\n",
            "{\"done\":1,\"kind\":\"answer\",\"score\":1,\"total\":1}\n-9007199254740992\n",
            "{\"kind\":\"end\",\"why\":\"tired\",\"words\":\"\"}\n",
            "{\"kind\":\"end\",\"why\":\"refused\",\"words\":\"\\u0007\"}\n",
            "{\"kind\":\"song\"}\n",
        ] {
            assert!(heard(raw.as_bytes()).is_err(), "{raw}");
        }
        let guards = format!(
            "{{\"guards\":[{}\"idle\"],\"kind\":\"ready\"}}\n",
            "\"idle\",".repeat(8)
        );
        assert!(heard(guards.as_bytes()).is_err());
        assert!(heard(&[0xff; 64]).is_err());
        assert!(heard(&vec![b' '; MAX_SAID + 1]).is_err());
    }

    /// The tests run with the 2 MiB of an ordinary thread, which the parser would use up at some thousand levels.
    #[test]
    fn deep_nesting_is_refused_before_it_is_parsed() {
        let nested = |levels: usize| "[".repeat(levels) + &"]".repeat(levels) + "\n";
        let said = |answer: String| {
            let line = "{\"done\":1,\"kind\":\"answer\",\"score\":1,\"total\":1}\n".to_owned();
            heard((line + &answer).as_bytes())
        };
        // The deepest that a problem accepts passes here too.
        let deepest = (1..100)
            .rev()
            .find(|levels| read_answer(nested(*levels).as_bytes()).is_ok());
        let deepest = deepest.unwrap();
        assert!(said(nested(deepest)).is_ok());
        assert!(said(nested(deepest + 1)).is_err());
        assert!(said(nested(100_000)).is_err());
        for flood in ["[", "{\"a\":", "[1,"] {
            let count = MAX_SAID / flood.len();
            assert!(heard(flood.repeat(count).as_bytes()).is_err());
            assert!(said(flood.repeat(count / 2)).is_err());
        }
        // Brackets within a text are only text, also after a quotation mark that belongs to it.
        let text = Json::from("\"\\".to_owned() + &"[".repeat(1_000));
        assert!(said(String::from_utf8(write_answer(&text).unwrap()).unwrap()).is_ok());
    }
}
