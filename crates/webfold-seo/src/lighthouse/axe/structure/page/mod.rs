//! Rules about the page as a whole: the document's ids, its frames, and the content the audit
//! could not see.
//!
//! These three families do not judge one element's semantics; they look at the document as a
//! whole — which ids it hands out, which frames it embeds, and which of its content was hidden
//! from the audit. They live together here.

mod frames;
mod hidden;
mod ids;

pub(super) use frames::{FRAME_FOCUSABLE_CONTENT, FRAME_TESTED, FRAME_TITLE_UNIQUE};
pub(super) use hidden::HIDDEN_CONTENT;
pub(super) use ids::{DUPLICATE_ID, DUPLICATE_ID_ACTIVE};
