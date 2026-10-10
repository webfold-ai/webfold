//! Native stand-in for Puppeteer's injected `PuppeteerUtil` helper object.

use super::eval::*;
use super::value::*;

impl Interp<'_> {
    pub(super) fn puppeteer_method(&mut self, name: &str, _args: &[V]) -> R<Option<V>> {
        Err(Ctl::Unsupported(format!("PuppeteerUtil.{name}")))
    }
}
