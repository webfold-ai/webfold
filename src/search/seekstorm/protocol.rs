//! The reference wire protocol: one `<COMMAND>\t<query>` line in, one integer line out.
//!
//! The reference engines (`tantivy-0.25`, `seekstorm-1.0.0`, `lucene-10.3.0-bp`) all speak
//! this protocol, and the reference's client (`src/client.py`) drives them through it. The
//! harness speaks it too, so the same client can drive webfold and the comparison is a
//! comparison and not a comparison of two measurement harnesses.
//!
//! | command | the answer |
//! |---|---|
//! | `COUNT` | the number of documents that match |
//! | `TOP_10` | the literal `1` — the reference throws the ten ids away and keeps the time |
//! | `TOP_10_COUNT` | the number of documents that match, counted alongside the top ten |
//! | anything else | `UNSUPPORTED` |

use std::io::{self, BufRead, Write};

use crate::search::seekstorm::index::{Arm, CorpusIndex};
use crate::search::seekstorm::query;

/// The three modes the reference protocol runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Count the matching documents; do not score them.
    Count,
    /// Find the ten best documents by BM25 score.
    Top10,
    /// Find the ten best documents by BM25 score, and count the matching documents.
    Top10Count,
}

impl Command {
    /// The command's name on the wire.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Count => "COUNT",
            Self::Top10 => "TOP_10",
            Self::Top10Count => "TOP_10_COUNT",
        }
    }

    /// The command with this name, if the protocol has one.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "COUNT" => Some(Self::Count),
            "TOP_10" => Some(Self::Top10),
            "TOP_10_COUNT" => Some(Self::Top10Count),
            _ => None,
        }
    }

    /// Every command, in the order the reference runs them.
    #[must_use]
    pub fn all() -> [Self; 3] {
        [Self::Count, Self::Top10, Self::Top10Count]
    }
}

/// The number of documents the top ten asks for.
pub const TOP_K: usize = 10;

/// Answer one protocol line.
///
/// The count and the top ten come from **one** candidate computation, the way the
/// reference's `TOP_10_COUNT` does both in one search.
#[must_use]
pub fn answer(index: &CorpusIndex, arm: Arm, command: Command, query: &str) -> u64 {
    let Some(parsed) = query::parse(query) else {
        return 0;
    };
    let (count, _hits) = index.search(&parsed, arm, TOP_K);
    match command {
        Command::Count => count,
        Command::Top10 => 1,
        Command::Top10Count => count,
    }
}

/// Serve the protocol on `input`, writing the answers to `out`.
///
/// Every answer is flushed: the reference's client reads one line per query and would
/// deadlock on a buffered answer.
pub fn serve(
    index: &CorpusIndex,
    arm: Arm,
    input: impl BufRead,
    out: &mut impl Write,
) -> io::Result<()> {
    for line in input.lines() {
        let line = line?;
        let mut parts = line.splitn(2, '\t');
        let command = parts.next().unwrap_or("");
        let query = parts.next().unwrap_or("");
        match Command::from_name(command) {
            Some(command) => {
                writeln!(out, "{}", answer(index, arm, command, query))?;
            }
            None => {
                // The reference's engines answer `UNSUPPORTED` for a command they do not
                // know, and the client records the query as unsupported.
                writeln!(out, "UNSUPPORTED")?;
            }
        }
        out.flush()?;
    }
    Ok(())
}
