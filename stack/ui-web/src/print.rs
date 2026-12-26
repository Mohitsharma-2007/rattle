//! Print the page, or one part of it, over `script`. Issue #1467.
//!
//! Owns: the snippet that prints and, for a part, what stays off the paper
//! meanwhile. Never absorbs: the channel rules, which stay `script`'s, or how
//! the paper looks, which is the app's own `@media print` styles.
//!
//! A part is printed from its place in the page, with its styles and the text
//! in its fields; it is no copy. Its siblings and those of its ancestors get an
//! attribute that hides them on paper and does nothing on the screen, and the
//! ancestors get one that takes their box away, so that a frame which
//! scrolls or cuts on the screen does not cut the paper. The browser's
//! `afterprint` takes them off again.
//!
//! The property it keeps, tested in `tests/print.rs`: no id that a caller
//! passes adds code to the snippet.

use crate::script::{ScriptError, run};
use json::quote;

/// Marks what stays off the paper. In a layer, `!important` beats the page's
/// own, so no style of the app brings a hidden part back.
const PART: &str = r#"
const marked = [];
const mark = (element, how) => { element.setAttribute("data-ui-print", how); marked.push(element); };
const part = document.getElementById(id);
if (!part || !document.body.contains(part) || part === document.body) throw new Error("the page has no part with the id " + id);
const sheet = new CSSStyleSheet();
sheet.replaceSync(`@media print { @layer ui-print {
  [data-ui-print=off] { display: none !important; }
  [data-ui-print=around] { display: contents !important; visibility: hidden !important; }
  [data-ui-print=part] { visibility: visible !important; position: static !important; }
  [data-ui-print=page] { display: block !important; height: auto !important; max-height: none !important; overflow: visible !important; }
} }`);
mark(part, "part");
for (let inner = part; inner !== document.body; inner = inner.parentElement) {
  const outer = inner.parentElement;
  for (const other of outer.children) if (other !== inner) mark(other, "off");
  mark(outer, outer === document.body ? "page" : "around");
}
mark(document.documentElement, "page");
document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
clean = () => {
  for (const element of marked) element.removeAttribute("data-ui-print");
  document.adoptedStyleSheets = document.adoptedStyleSheets.filter(other => other !== sheet);
};"#;

/// The snippet that prints the part with this id, or the page.
pub(crate) fn snippet(part: Option<&str>) -> String {
    let mut code = String::from("let clean = () => {};");
    if let Some(id) = part {
        code.push_str("\nconst id = ");
        quote(id, &mut code);
        code.push(';');
        code.push_str(PART);
    }
    code.push_str(
        "
await new Promise(done => {
  addEventListener(\"afterprint\", done, {once: true, signal: channel.signal});
  channel.signal.onabort = done;
  if (channel.signal.aborted) done(); else print();
});
clean();",
    );
    code
}

/// Opens the browser's print dialog for the page, once this event is handled
/// and what it changed is on the page. `channel` gets `js::Answer::Done`
/// when the dialog is closed; a browser does not say whether the person
/// printed or not.
pub fn page(channel: &str) -> Result<(), ScriptError> {
    run(channel, &snippet(None))
}

/// The same with nothing on the paper but the element with this `id`. The
/// answer is `js::Answer::Failed`, and no dialog opens, if the page has none.
pub fn part(channel: &str, id: &str) -> Result<(), ScriptError> {
    run(channel, &snippet(Some(id)))
}
