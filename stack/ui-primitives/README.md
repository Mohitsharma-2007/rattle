# ui-primitives

Accessible primitive components for the Rattle UI library, tracked in [#327](https://github.com/openrattleorg/rattle/issues/327). It builds on [`ui`](../ui/README.md), and takes its calendar arithmetic from [`datetime`](../datetime/README.md).

Each component is a plain state value, with a `key` method for the keyboard on the ones that are operated (the read-only ones have none), and a view that builds an element tree with the roles, states and relations a screen reader needs. There is no styling: every part carries `data-part` (what it is) and `data-state` (`open`, `closed`, `on`, `off`, `active` ...) for any stylesheet to hook. The views are element trees, so every renderer shows them. Moving focus belongs to the renderer: a key method returns a `Reply` saying where focus goes (`Target::Trigger` or `Target::Item(n)`) and what was chosen.

| File | Owns |
|---|---|
| [`src/dialog.rs`](src/dialog.rs) | A modal dialog: Tab and Shift+Tab stay inside, Escape closes, focus goes back to the opener |
| [`src/alert_dialog.rs`](src/alert_dialog.rs) | A question that must be answered: starts on the cancel button, Tab stays on the buttons, Escape cancels only if there is a cancel button, a click outside leaves it open |
| [`src/popover.rs`](src/popover.rs) | A button and a panel; Escape or a click outside closes it |
| [`src/menu.rs`](src/menu.rs) | A menu button: arrows go round the items, Home/End, typeahead, Enter chooses, Escape and Tab close, even with every item disabled |
| [`src/context_menu.rs`](src/context_menu.rs) | The menu of an area: opens by right click, a long press, the menu key or Shift+F10, and stays inside the window |
| [`src/tabs.rs`](src/tabs.rs) | Tabs: Left/Right select and go round, only the selected tab takes Tab, other panels hidden |
| [`src/accordion.rs`](src/accordion.rs) | Headings with buttons that show or hide named regions, one or several open |
| [`src/slider.rs`](src/slider.rs) | A whole-number slider: arrows, Page Up/Down, Home/End, clamped and snapped to steps |
| [`src/switch.rs`](src/switch.rs) | An on/off switch: Space or Enter flips it |
| [`src/tooltip.rs`](src/tooltip.rs) | A tip shown on focus or hover that describes its trigger; Escape hides it |
| [`src/hover_card.rs`](src/hover_card.rs) | A link with a panel about where it leads: opens on hover after a rest or on focus at once, stays while the pointer or focus is on it, Escape closes it |
| [`src/select.rs`](src/select.rs) | A combobox over a listbox: opens on the choice, Up/Down, typeahead, Enter chooses, Escape cancels |
| [`src/combobox.rs`](src/combobox.rs) | A text box that filters a list: matches any part of a label, arrows go round the matches, Enter chooses, Escape or leaving puts the choice back |
| [`src/number_field.rs`](src/number_field.rs) | A whole number typed or stepped by arrows and buttons: kept within its limits, half-typed text left alone until the user is done |
| [`src/calendar.rs`](src/calendar.rs) | A month as a grid: arrows by day and week, Page Up/Down by month, Home/End in the week, disabled days and limits |
| [`src/date_picker.rs`](src/date_picker.rs) | A button showing the chosen day that opens a calendar; choosing or Escape closes it |
| [`src/week.rs`](src/week.rs) | The day a week starts on, by the place or the language of a locale |
| [`src/color_picker.rs`](src/color_picker.rs) | A colour by hue, saturation and lightness sliders or typed as `#rrggbb`; greys keep the last hue |
| [`src/toggle_group.rs`](src/toggle_group.rs) | Buttons that stay pressed, one at most or any number, as one Tab stop |
| [`src/toolbar.rs`](src/toolbar.rs) | Buttons and toggle groups in a row as one Tab stop: Left/Right go round all of them, Tab comes back to the last one used |
| [`src/navigation_menu.rs`](src/navigation_menu.rs) | The links of a site, some behind buttons that open one panel at a time; the current page is marked, Escape goes back to the button |
| [`src/sidebar.rs`](src/sidebar.rs) | Navigation beside the page that folds away in a narrow window and gives focus back to its button |
| [`src/virtual_list.rs`](src/virtual_list.rs) | A list of any length that builds only the rows near the visible part and the focused one; rows of different heights, measured as they show |
| [`src/scroll_area.rs`](src/scroll_area.rs) | A part that scrolls, with a scroll bar to style: the thumb is dragged, a press beside it moves a page, and the area takes the keys |
| [`src/pull_to_refresh.rs`](src/pull_to_refresh.rs) | A list that loads again when a finger pulls it down from its top, or by its button |
| [`src/resizable_panels.rs`](src/resizable_panels.rs) | Panels with dividers moved by dragging or the arrow keys, never below each panel's smallest size; another window size shares the room as before |
| [`src/carousel.rs`](src/carousel.rs) | Slides that move on by themselves, but not under the pointer or focus, nor for people who ask for less motion; a slide the user goes to stays |
| [`src/data_table.rs`](src/data_table.rs) | A table whose column names sort up, down and not at all, with a filter under each; equal rows keep their order, empty cells come last |
| [`src/tree_view.rs`](src/tree_view.rs) | Names inside names: Right opens or goes in, Left closes or goes out, a letter finds a visible name |
| [`src/rich_text.rs`](src/rich_text.rs) and [`src/rich_text/`](src/rich_text/) | The document of a rich text editor: paragraphs, headings and lists with bold, italic and links, a selection, undo by the word, compositions, and pasted HTML read down to those. [Not editable in a browser yet](#rich-text) |
| [`src/toast.rs`](src/toast.rs) | Toasts in a polite region, errors in an assertive one, closing on time, by button or by Escape |
| [`src/progress.rs`](src/progress.rs) | A read-only progress bar: a value in a range, or no value while it is indeterminate |
| [`src/loading.rs`](src/loading.rs) | A spinner and a skeleton: announced waits that take no focus |
| [`src/avatar.rs`](src/avatar.rs) | An avatar: the image, or the name's initials when it fails |
| [`src/badge.rs`](src/badge.rs) | A badge: a count that caps at its maximum and hides at zero |
| [`src/separator.rs`](src/separator.rs) | A horizontal or vertical divider: announced when meaningful, ignored when decorative; never a Tab stop |
| [`src/breadcrumb.rs`](src/breadcrumb.rs) | A breadcrumb: the trail ending in the current page, with decorative separators |
| [`src/pagination.rs`](src/pagination.rs) | Pagination: page numbers with gaps, and Previous/Next that stop at the ends |
| [`src/roving.rs`](src/roving.rs) | The shared arrow, Home/End and typeahead model, skipping disabled items |
| [`src/key.rs`](src/key.rs) | `Key`, read from the platform's key names |
| `src/tests.rs` and [`src/tests/`](src/tests/) | Keyboard and accessibility-tree tests, one file per component |

## Example

```rust
use ui_primitives::{switch::Switch, Key};

let mut wifi = Switch::new(false);
wifi.key(Key::Space);               // on
let view = wifi.view("Wi-Fi")?;     // <button role="switch" aria-checked="true" data-state="on">Wi-Fi</button>
```

## What the app does

The components hold state and markup; the app passes them what happened. For those that need more than clicks and keys:

| Component | What to pass on |
|---|---|
| Alert dialog | A click on a button is `answer(Answer::Confirm)` or `answer(Answer::Cancel)`; a click elsewhere is `click_outside` |
| Hover card | Pointer and focus going in and out of the link and the card, and the time that passed (`tick`); `wait` says how long until it matters |
| Context menu | The `contextmenu` event with its default prevented (`open`), a `longpress` gesture (`hold`), every `pointerdown` on the page (`press`), and once the open menu is measured, `fit` with its size and the window's. In the stylesheet, turn off text selection and `-webkit-touch-callout` in the area, or a long press starts those as well |
| Combobox, number field | The text of the box after each edit (`type_text`), and focus going out (`leave`). A key they do not take is the text box's own: leave its default alone |
| Date picker | Today's date, the words of the user's language (`calendar::Words`), and `calendar().turn(±1)` for a click on the buttons beside the title |
| Colour picker | The text of the box, and `drag` with the value under the pointer |
| Navigation menu | `leave` when focus or a click goes outside it, or a link is followed |
| Sidebar | The same, and the width of the window when it changes, with whether focus is in the sidebar |
| Data table | A click on a column name (`press`), and the text of a filter after each edit (`filter`); `shown` says which of its rows are shown |
| Virtual list | How far it is scrolled (`scroll`), the height of the visible part (`set_view`) and of each row built (`measured`); after each change, scroll to `top` |
| Scroll area | The lengths of the content and the view (`resize`), the position when it scrolls (`scroll`), and the pointer on the bar: `press`, `drag`, `release`; after each change, scroll to `position` |
| Pull to refresh | The position when it scrolls (`scroll`), and the first finger: `press`, `drag`, `release`, or `cancel` when the platform takes the touch over. Load when `release` or `refresh` (the button) returns true, then call `done` |
| Resizable panels | `drag` with the position of the pointer, and `resize` with the room for the panels, without the dividers |
| Carousel | Pointer and focus going in and out, the time that passed (`tick`), whether the user asks for less motion, and clicks: `press_play`, `previous`, `next`, `show` |
| Tree view | A click on a name (`click`) or beside it, where the stylesheet draws the open or closed mark (`toggle`) |

## Rich text

`RichText` is an editor without its surface. The app tells it what the user did (`insert_text`, `split` for Enter, `backspace`, `toggle(Mark::Bold)`, `set_kind`, `set_link`, `paste_html`, `undo` ...) and shows its `view`; `document()` is the text to keep.

```rust
use ui_primitives::rich_text::{Mark, RichText};

let mut editor = RichText::default();
editor.paste_html("<h1 onclick='x()'>Plan</h1><p>See <a href='javascript:x()'>this</a><script>x()</script>").unwrap();
editor.toggle(Mark::Bold).unwrap();
editor.insert_text(" now").unwrap();  // a heading "Plan", and a paragraph "See this now" with "now" in bold
editor.undo();                        // without " now"
```

| Rule | What it means |
|---|---|
| HTML is read, never kept | The reader builds blocks, bold, italic and links from the few elements it knows. Scripts, styles, frames, SVG and drop-down lists go with their content; of any other element and attribute only the text inside stays. Of a `style` only `font-weight` and `font-style` are read |
| A link leads where it seems to | `Link::new` is the only way to make one, typed or pasted: `http`, `https` or `mailto`, with a host, and without a user, spaces, backslashes or characters that don't show. A pasted link that fails is its text |
| One undo is one word | With the spaces after it. So is a run of deleted letters, a whole composition of an input method, or one other edit. A cancelled composition leaves no step |
| There are limits | A document holds 1,000,000 characters and 20,000 blocks, runs and line breaks, pasted HTML 4 MiB, and an edit past that is refused: it returns `Refused` and leaves the text as it was. Undo keeps 100 steps and 16 MiB, and past that the oldest steps go |

Pass `text/plain` to `paste_text` when `paste_html` is refused or finds nothing. Plain text takes the marks at the insertion point. Each linked run counts its address against the character limit. In the middle of a composition, a paste that not even an empty document has room for is refused, and the composition goes on. Any other edit makes the text composed so far final first, also when it is then refused. Positions count characters. When the platform says which range a key deletes, pass that to `delete_range`: `backspace` and `delete` know letters with combining marks, joined emoji and flags, but not the vowel signs of every script.

Not there yet:

- The surface that takes typing in a browser, its shortcuts and its browser tests (the second part of [#1458](https://github.com/openrattleorg/rattle/issues/1458)). Until then the view is not `contenteditable`.
- Lists inside lists: pasted ones become one level.

## Right to left

In a page from right to left, "on" is to the left. The components count from where lines start and take `Key::Right` as the way on, so the app turns what comes from the keyboard and the pointer, once, before it passes it on:

```rust
use ui::i18n::TextDirection;
use ui_primitives::{slider::Slider, Key};

let direction = TextDirection::of("ar"); // or `Translations::direction`
let mut volume = Slider::new(0, 10, 1, 5);
let key = Key::from_name("ArrowLeft", false).unwrap();
volume.key(key.in_direction(direction));
assert_eq!(volume.value(), 6);
assert_eq!(direction.from_start(30.0, 400.0), 370.0); // a pointer in a row 400 wide
```

A browser counts `scrollLeft` down from zero there: pass its absolute value to `scroll`, and scroll to minus `position`. A context menu opens at the pointer, with `left` and `top` as ever; an app that wants it to the left of the pointer places it so itself. [The example](examples/rtl.rs) is one page in English and Arabic.

## Tests

`stack/test.sh ui-primitives` runs them. Each component's tests read its view through `ui::a11y::tree` and `focus_order`, the tree and Tab order a screen reader and keyboard get. The dialog test checks that Tab and Shift+Tab go round inside it, that focus outside is pulled in, and that Escape returns focus to the opener and takes the dialog out of the tree. `stack/controls.py ui-primitives` breaks each behaviour on purpose and checks that exactly its test fails.

`python3 -B stack/ui-primitives/test_touch.py` builds [the touch example](examples/touch.rs) for the browser and touches it in a phone-sized Chrome or Chromium: a long press opens the menu and its lift chooses nothing, the scroll area follows the finger and flings while the page stays still, and a pull from the top loads again. Set `CHROME` to pick the browser. The example also shows how an app puts its listeners on the parts of a component.

`python3 -B stack/ui-primitives/test_rtl.py` does the same with [the page in English and Arabic](examples/rtl.rs): with real keys and a mouse, tabs, a divider and a scroll bar must go the way the arrow or the mouse goes, in both directions.
