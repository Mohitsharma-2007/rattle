# ui-state

Signals and the app runtime for the Rattle UI library: the `ui-state` layer of [RFC 0058](../../rfcs/0058-front-end.md), tracked in [#56](https://github.com/openrattleorg/rattle/issues/56). It builds on [`ui`](../ui/README.md).

| File | Owns |
|---|---|
| [`src/action.rs`](src/action.rs) | `Action` starts tasks on demand and signals pending, success or failure |
| [`src/forms.rs`](src/forms.rs) | Named controls backed by signals, field and form validation, and submit snapshots |
| [`src/context.rs`](src/context.rs) | `Context` shares values with descendants by type, and root values with the whole app |
| [`src/props.rs`](src/props.rs) | `Prop` (a plain prop hooks can follow), `Callback` (one identity across renders) and `Pure` (a child that reruns only when its props change) |
| [`src/mounted.rs`](src/mounted.rs) | `ElementRef` and `Mounted` (read an element's rectangle, scroll it, focus it) and `Bridge` (the renderer answers those requests) |
| [`src/observe.rs`](src/observe.rs) | `Observers`: resize and visibility events on elements, from the renderer's layout reports, with no polling |
| [`src/window.rs`](src/window.rs) | `Window`: the window's size and media query signals, from the renderer's reports, with no platform call |
| [`src/coroutine.rs`](src/coroutine.rs) | `Coroutine` (a task that lives as long as its component), `Handle` (sends it messages) and `Writer` (its signal writes, applied between renders) |
| [`src/globals.rs`](src/globals.rs) | `Global` signals and memos declared once at module level; `Globals` is each app's own copy |
| [`src/i18n.rs`](src/i18n.rs) | `Translations`: a message catalog with a locale signal and low-level subscriptions |
| `src/components.rs` | `Tree` and `Scope`: plain-function components with typed props and children as a prop; each instance keeps its state by key or place and reruns only when its props, its state or a signal it read changed |
| `src/signals.rs` | `Signals<T>`: values that remember who read them, so a write wakes only those readers |
| [`src/reactive.rs`](src/reactive.rs) | `Reactive<T>` tracks memo and effect inputs, settles derived values and runs effects after a view update |
| [`src/suspense.rs`](src/suspense.rs) | Show a placeholder while a region waits for its resources, and run a component's hook once every boundary above it has resolved |
| [`src/resource.rs`](src/resource.rs) | `Resource` tracks inputs and polls the current async load |
| [`src/query.rs`](src/query.rs) | `Queries`: one shared copy of what the server answered, by key, with `invalidate` and changes shown before the server agrees |
| [`src/boundary.rs`](src/boundary.rs) | `Boundary<E>` keeps one subtree or its render failure until retry |
| [`src/keyed.rs`](src/keyed.rs) | `Keyed<S>` keeps each row's state across changes to list order |
| [`src/lifecycle.rs`](src/lifecycle.rs) | `Lifecycle` runs mount, ready and destroy hooks for a component tree |
| [`src/events.rs`](src/events.rs), [`src/events/data.rs`](src/events/data.rs) | Every standard event with typed data, listener lookup, cancellation, and `unsupported` for what a renderer can't deliver |
| [`src/shortcuts.rs`](src/shortcuts.rs) | `Shortcut` and `ShortcutRegistry`: register key/modifier combinations, report conflicts with the registered priority, simulate triggers and unregister, with no OS API |
| [`src/router.rs`](src/router.rs) | Typed routes, links, redirects and in-memory history |
| [`src/links.rs`](src/links.rs) | Links that navigate inside the app, and the clicks left to the browser |
| [`src/layouts.rs`](src/layouts.rs) | Nested layouts with an outlet for the page, kept mounted between pages that share them |
| `src/files.rs` | `FileInfo` for a dropped or picked file, `FileSource` to read it in chunks that must add up to the size announced, `read_all`/`read_text` with a limit, `accepts` for `accept` lists, and `MemoryFiles` for tests |
| `src/transfer.rs` | `Transfer`: the data and files a drag carries and the effects it allows; `source` finds the `draggable` element and its `data-drag-*` data, `target` the nearest `data-drop-accept` zone that takes it |
| [`src/devtools.rs`](src/devtools.rs) | `log` with sinks for a terminal, a phone's system log and tests; the dev overlay for build errors; the inspector of components (`Tree::outline`) and signals (`Signals::census`) |
| [`src/testing.rs`](src/testing.rs) | `Screen`: run an app headless, find elements by role and name, text or attribute, click, type and submit, and read the screen back |
| `src/runtime.rs` | `App` and `Runtime`: messages in, patches out, in the Elm style the RFC prefers for proofs |
| [`src/sorted.rs`](src/sorted.rs) | `read_sorted_by_key` and `peek_sorted_by_key` sort references to list items |
| [`src/selector.rs`](src/selector.rs) | `Selector<K>` wakes readers of the previous and newly selected keys |
| [`src/mapped.rs`](src/mapped.rs) | `Mapped<T, U>` borrows a field or another part of a signal for read-only access |
| `src/render_writes.rs` | The debug-build warning for a signal written while a component renders |
| [`src/timers.rs`](src/timers.rs) | `Timers` and the `Scope::interval` and `Scope::timeout` hooks cancel timers on unmount |
| `src/tests.rs` and [`src/tests/`](src/tests/) | The properties below |

## What it keeps

| Property | Checked by |
|---|---|
| A component's log reaches every attached sink once, in order; below the minimum nothing is written or built | `devtools::a_component_logs_once_to_every_sink_in_order`, `devtools::below_the_minimum_nothing_is_written_or_built` |
| A log from inside a sink is dropped, and no message can end a log line or drive a terminal | `devtools::a_log_from_inside_a_sink_is_dropped_not_recursed`, `devtools::no_message_can_end_a_line_or_drive_a_terminal` |
| The overlay names each build problem in order; the inspector shows the live tree and signals | `devtools::the_overlay_names_each_problem_or_is_absent`, `devtools::the_inspector_shows_the_live_tree_and_the_signals` |
| Two quick presses cancel or queue as declared | `a_second_press_cancels_before_starting_the_replacement`, `queued_presses_start_in_order_even_after_an_error` |
| An action wakes its button on pending, failure and success | `the_button_updates_only_when_its_action_changes` |
| Unmount releases a pending task and its queue | `unmount_drops_the_task_and_queued_inputs` |
| Each app instance gets its own copy of a global: a write in one never shows in another | `globals::two_app_instances_each_get_their_own_copy_of_a_global` |
| A store write wakes only that leaf's readers; adding, removing or moving an item wakes only the list's order readers, and an item keeps its handles when it moves | `stores::a_store_wakes_like_a_plain_model_over_generated_runs`, `stores::a_write_to_one_field_wakes_only_its_readers` |
| A removed item's handles read nothing, even after a new item takes its key | `stores::a_removed_item_never_comes_back_through_an_old_handle` |
| A child reads its nearest provider, and switching scopes moves the signal subscription | `descendants_read_the_nearest_provider_of_each_type`, `changing_context_moves_the_effect_subscription` |
| A locale change wakes only the signal readers that subscribed; numeric-reader wake/reread is tested | `i18n::locale_reads_subscribe_and_wake_only_their_readers`, `i18n::locale_is_normalized_at_entry` |
| A message with values, counted or not, follows the locale and wakes only the readers that subscribed | `i18n::filled_messages_follow_the_locale_and_wake_their_readers` |
| An app runtime renders translated text after locale messages using untracked reads, not component subscriptions | `i18n::an_app_renders_translations_and_fallbacks_when_locale_changes` |
| A write wakes every reader of that signal once, in the order they first read it, and no one else | `signals_wake_exactly_their_readers_in_order`, against a plain model over 400 generated runs |
| A handle to a dropped signal never reads the value that took its slot | `a_dropped_handle_never_reads_the_value_that_reused_its_slot` |
| Handles from another component cannot overwrite signals or remove effects | `a_foreign_handle_cannot_mutate_or_drop_the_same_slot`, `handles_from_another_component_cannot_alias_local_slots` |
| One change runs a memo once, even when paths of different lengths meet | `a_memo_runs_once_per_changed_input`, `a_diamond_with_unequal_paths_never_shows_a_partial_update` |
| A memo replaces old subscriptions on a branch change and only wakes readers for a new result | `a_memo_replaces_its_reads_when_the_branch_changes`, `equal_memo_values_do_not_wake_readers` |
| Cleanup runs once before each rerun and on removal | `effect_runs_after_apply_and_cleans_up_before_rerun_and_removal` |
| Effects cannot feed themselves, directly, through a memo or through another effect | `effect_cannot_write_its_own_input`, `effects_cannot_feed_each_other` |
| Two loads reveal one complete view and nested regions settle independently | `two_loads_reveal_one_complete_view`, `a_nested_boundary_can_wait_without_hiding_its_parent` |
| A suspended server region emits its HTML once | `suspended_regions_stream_independently_and_only_once` |
| A new request replaces the old one and unmount cancels a pending load | `only_the_latest_load_is_displayed_and_unmount_cancels_it` |
| A changed input hides a ready value or an error before a replacement runs | `a_changed_input_hides_the_result_before_and_after_the_flush` |
| Two readers of one key make one request, and `invalidate` makes one more for both | `query::two_readers_of_one_key_make_one_request`, `query::invalidate_loads_once_for_both_readers_and_keeps_the_old_value_on_screen` |
| A change is on screen at once, and a refused one brings the old value back | `query::a_refused_action_brings_the_old_value_back`, `query::a_refused_change_leaves_the_others_and_a_newer_answer` |
| An accepted change stays on screen until an answer that knows about it arrives | `query::an_accepted_change_stays_until_the_next_answer` |
| A failed child shows a fallback while its sibling keeps updating | `failing_child_leaves_its_sibling_live` |
| A reorder keeps each row's state and duplicate keys leave the old list intact | `reordering_preserves_every_row_and_its_state`, `duplicate_keys_do_not_partly_update_a_list` |
| Hooks run once per component, children before parents | `nested_hooks_run_once_children_first` |
| Submitting a valid form collects five control types by name | `editing_then_submitting_collects_all_five_controls_by_name` |
| Field and cross-field errors prevent submission | `invalid_submit_shows_field_and_cross_field_errors_without_sending` |
| A click bubbles from the button until stopped, with one view update for all signal writes | `a_click_bubbles_from_the_button_unless_stopped` |
| An async handler finishes before its follow-ups and patches | `an_async_handler_finishes_before_the_result_is_returned` |
| Async dispatch keeps the synchronous handler and bubbling behavior | `async_dispatch_preserves_synchronous_handlers_and_bubbling` |
| An invalid target cannot trigger ancestor handlers | `invalid_targets_never_trigger_ancestor_handlers` |
| Routes round-trip through links and back/forward visits three pages | `routes_round_trip_and_history_visits_three_pages` |
| Query and fragment fields round-trip, and a bad page number identifies the field | `typed_query_and_fragment_round_trip_special_characters`, `bad_query_values_report_the_field` |
| A link click, back and a redirect each leave the history a browser would | `a_click_back_and_a_redirect_each_leave_the_history_a_browser_would` |
| Other sites, modifier and middle clicks, `target`, `download` and `rel="external"` are left to the browser | `the_browser_keeps_other_sites_new_tabs_and_downloads` |
| Going back lands where the page was left; a new page starts at the top or its fragment | `going_back_restores_the_scroll_and_a_new_page_starts_at_the_top_or_its_fragment` |
| Going between two pages under one layout keeps the layout mounted, and its nodes: every patch is inside the outlet | `going_between_two_pages_under_one_layout_keeps_the_layout_mounted` |
| A layout's name at another depth is another layout | `a_layout_of_the_same_name_at_another_depth_is_another_layout` |
| Pages and error pages sit in their layouts; a layout without exactly one outlet is a 500 | `pages_and_error_pages_sit_in_their_layouts_and_a_layout_needs_one_outlet` |
| A redirect loop changes nothing; a chain of `MAX_REDIRECTS` arrives | `a_redirect_loop_goes_nowhere_but_a_long_chain_arrives` |
| Bad links leave history intact and a new branch replaces forward entries | `a_shadowed_or_unrepresentable_link_does_not_change_history`, `a_new_branch_replaces_only_the_forward_entries` |
| A headless screen, built only from the patches, is the app's view after every click, typing and removal | `testing::the_screen_after_every_action_is_the_view_reached_by_patches` |
| Finding by role, text or attribute is strict (none and several are errors) and skips what a screen reader can't see | `testing::finding_is_strict_and_sees_what_a_screen_reader_sees` |
| A disabled control takes no click | `testing::a_disabled_control_takes_no_click` |
| The patches turn what was shown into the view of the new state | `patches_turn_what_was_shown_into_the_new_view` |
| Messages, follow-ups included, run first in, first out | `follow_up_messages_run_first_in_first_out` |
| A run that never settles stops at `MAX_MESSAGES` and shows nothing new | `a_run_that_never_settles_stops_and_shows_nothing_new` |
| A sorted view keeps the list's order for equal keys and changes neither the list nor its items | `sorted::a_sorted_view_is_stable_and_leaves_the_list_in_its_own_order` |
| A hook waits for every pending boundary above it, and for no other | `after_suspense::a_hook_waits_for_every_pending_boundary_above_it`, `after_suspense::a_pending_boundary_holds_back_only_its_own_subtree` |
| A value a nested component provides at the root reaches the root, siblings and components already live | `root_context::a_nested_component_provides_for_the_root_its_siblings_and_live_components` |
| Selecting among 10,000 rows reruns the two that change and scans no other key | `selector::selecting_among_ten_thousand_rows_rerenders_only_the_two_that_change`, `selector::a_selection_among_ten_thousand_keys_does_not_scan_them` |
| A mapped signal borrows its part of the parent's latest value, and a write to the parent wakes its readers once | `mapped::a_mapped_signal_borrows_the_field_from_the_parents_latest_value`, `mapped::a_write_to_the_parent_wakes_each_mapped_reader_once` |
| Each signal write in a render warns once in debug builds, even when it changes memos | `render_writes::a_set_or_an_update_during_render_warns_and_names_the_component`, `render_writes::a_write_warns_for_the_source_but_not_its_memos` |
| A query matches when every one of its conditions holds, each threshold included on its own side; an empty query matches whatever the environment | `window::a_query_matches_at_the_boundaries_and_only_when_every_condition_holds` |
| A resize wakes only the readers of the size signal, each once, in the order they first read it | `window::a_resize_wakes_only_the_readers_of_the_size_signal_in_order` |
| Reporting the same value again wakes no one | `window::reporting_the_same_values_again_wakes_no_one` |
| A query's readers are woken only when that query starts or stops matching | `window::a_query_wakes_its_readers_only_when_it_starts_or_stops_matching` |
| A reader of several signals is woken once, size readers first | `window::a_reader_of_several_signals_is_woken_once_size_readers_first` |
| Unsubscribe forgets a reader in both the size and the query signals, and a signal of another window reads nothing | `window::unsubscribe_forgets_a_reader_in_both_the_size_and_the_query_signals`, `window::a_query_signal_from_another_window_reads_nothing` |
| Removing a component, or any above it, cancels its timers and releases their callbacks | `timers::removing_a_parent_cancels_its_descendants_timers_and_releases_their_bodies` |

These are tests today, not proofs, as in `ui`.

## Signals across threads

`Signals<T>` is `Send` when `T: Send` and `Sync` when `T: Sync`. Share a
store between threads with `Arc<Mutex<Signals<T>>>` when `T: Send + Sync`;
the mutex provides exclusive access for writes while preserving the
existing borrowed API.

```rust
use std::sync::{Arc, Mutex};
use std::thread;
use ui_state::signals::Signals;

let mut signals = Signals::new();
let count = signals.create(0u32);
let signals = Arc::new(Mutex::new(signals));

let worker = {
    let signals = Arc::clone(&signals);
    thread::spawn(move || {
        let mut signals = signals.lock().unwrap();
        signals.set(count, 1).unwrap();
    })
};
worker.join().unwrap();

let signals = signals.lock().unwrap();
assert_eq!(signals.peek(count), Some(&1));
```

The mutex serializes access to the signal store. It does not make other UI
state or a renderer thread-safe; those have their own APIs and tests.

## An app

An element asks for a message with an attribute such as `data-on-click="add"`. The renderer passes `"add"` to `Runtime::event`, then applies the patches it returns.

```rust
impl App for Counter {
    type State = u32;
    type Msg = ();
    fn update(n: &mut u32, _: (), _: &mut Outbox<()>) { *n += 1 }
    fn view(n: &u32) -> Element { /* a div with the count and a button */ }
    fn message(name: &str) -> Option<()> { (name == "add").then_some(()) }
}
```

## Typed events

For a typed event, the renderer calls `Runtime::event_at` once with the
target's path in the current view. The root is `[]`. Each index counts all
children, including text. The runtime finds the listeners on that path and
calls `App::on_event` from target to root. Its default implementation uses
`App::message` and `App::update` for existing apps.

```rust
use ui::element::{Element, Node};
use ui_state::events::{Control, Event};
use ui_state::runtime::{App, Outbox, Runtime};

struct Editor;
impl App for Editor {
    type State = String;
    type Msg = ();
    fn message(_: &str) -> Option<()> { None }
    fn update(_: &mut String, _: (), _: &mut Outbox<()>) {}
    fn view(text: &String) -> Element {
        let input = Node::new("input").unwrap().attr("data-on-input", "edit").unwrap();
        Element::node(input.attr("value", text).unwrap())
    }
    fn on_event(text: &mut String, name: &str, event: Event, _: &mut Control, _: &mut Outbox<()>) {
        if let ("edit", Event::Input { value }) = (name, event) {
            *text = value.to_owned();
        }
    }
}

let mut app = Runtime::<Editor>::new(String::new());
let result = app.event_at(&[], Event::Input { value: "hello" });
assert_eq!(app.state(), "hello");
assert_eq!(result.patches.unwrap().len(), 1);
```

An element listens with `data-on-<name>`, using the standard event name.
Every standard event has a variant with typed data
([#316](https://github.com/openrattleorg/rattle/issues/316)):

| Variant | Names | Data |
|---|---|---|
| `Click`, `Input`, `Submit`, `KeyDown` | `click`, `input`, `submit`, `keydown` | `x, y`; `value`; none; `key` |
| `Pointer(PointerKind, Pointer)` | `pointerdown` … `lostpointercapture` | id, type (mouse, pen, touch), position, buttons, pressure, size, modifiers |
| `Mouse(MouseKind, Mouse)` | `dblclick`, `auxclick`, `contextmenu`, `mousedown` … `mouseleave` | position, button, buttons, modifiers |
| `Touch(TouchKind, Touch)` | `touchstart`, `touchmove`, `touchend`, `touchcancel` | all touches and the changed ones (id, position, radius, force) |
| `Wheel(Wheel)` | `wheel` | deltas, unit (pixel, line, page), position |
| `Key(KeyKind, Key)` | `keydown`, `keyup` | key, code, repeat, composing, modifiers |
| `Focus(FocusKind)` | `focus`, `blur`, `focusin`, `focusout` | none |
| `Clipboard(ClipboardKind, Clipboard)` | `copy`, `cut`, `paste` | text |
| `Drag(DragKind, Drag)` | `dragstart` … `drop` | position, the `Transfer` (data by type, files, allowed effects), modifiers |
| `Media(MediaKind, Media)` | `play`, `pause`, `ended`, `timeupdate` and 18 more | current time, duration, volume, rate, muted, paused, ended |
| `Animation(AnimationKind, Animation)` | `animationstart`, `animationend`, `animationiteration`, `animationcancel` | name, elapsed, pseudo-element |
| `Transition(TransitionKind, Transition)` | `transitionrun` … `transitioncancel` | property, elapsed, pseudo-element |
| `Scroll(ScrollKind, ScrollPosition)` | `scroll`, `scrollend` | top, left |
| `Selection(SelectionKind, Selection)` | `selectstart`, `select`, `selectionchange` | start, end, text |
| `Form(FormKind, Form)` | `change`, `beforeinput`, `invalid`, `reset` | value, and the files a file input picked |
| `Gesture(GestureKind, Gesture)` | `tap`, `doubletap`, `longpress`, `swipe`, `pinch` | position, distance moved, scale, whether it has ended |

`KeyDown { key }` is the short form of `Key(KeyKind::Down, ..)`; both reach
`data-on-keydown`. `events::names()` lists all 88 names. A renderer
publishes the names it delivers, and `events::unsupported(delivered)`
lists the rest, so an app can tell what a platform can't send. The web
renderer sends them all (`ui_web::unsupported()` is empty), with three
limits: it sends `keydown` in its short form, a drag names its files only
when they are dropped, and a handler can't yet set what a drag carries.

An event runs the target's handler, then its ancestors'. As in a web page,
`pointerenter`, `pointerleave`, `mouseenter`, `mouseleave`, `focus`, `blur`,
`invalid` and the media and scroll events run the target's alone
(`Event::bubbles`).

Handlers can write signals and send follow-ups. Follow-ups run after
bubbling, before the single call to `view`. A handler can call
`control.stop_propagation()` to skip ancestors or `control.prevent_default()`
to cancel the native action. The renderer must honor both flags on
`result.control` even if `result.patches` reports `Runaway`.

### Touch gestures

`data-on-tap`, `data-on-doubletap`, `data-on-longpress`, `data-on-swipe` and
`data-on-pinch` hear what a finger or a pen does. A mouse makes none of them:
it has `click`, `dblclick` and the wheel. [`gestures`](src/gestures.rs) tells
them apart in Rust, the same for every renderer:

| Gesture | What it takes |
|---|---|
| tap | up within 0.5 s, less than 10 pixels from where it went down |
| double tap | a second tap on the same element, down within 0.3 s and 40 pixels of the first; it comes after that second tap's own `tap` |
| long press | held for 0.5 s without straying 10 pixels; heard while the finger is still down, and no tap follows |
| swipe | 30 pixels or more, up within 0.5 s; `gesture.direction()` is the way it went |
| pinch | two fingers; one event per move with `scale` against 1 at the start, and a last one with `ended` |

The element the first finger went down on hears the gesture, wherever the
finger lifts, and then its ancestors do. There is no rotation yet, and no
swipe that is reported while the finger still moves (`pointermove` has that).

A renderer feeds `Gestures` each `Contact` with its time, and a `Phase::Wake`
after it and again at `next_deadline()`, then dispatches what comes back. The
browser host does this for any app that listens for a gesture.

### Async event handlers

A handler or an `update` that has to wait spawns a future, which ends in a
message:

```rust
Msg::Load => {
    state.status = "loading".to_owned();
    send.spawn(async { Msg::Loaded(load().await) });
}
```

The change to the state is drawn at once, and other events run during the
wait. The future owns what it needs (it is `Send + 'static`) and never
borrows the state. The dispatch that spawns it polls it once; later, the
renderer calls `Runtime::resume` when something may have woken it, and any
other dispatch goes on with it too. One that only wakes itself counts
towards the dispatch budget and ends as `Runaway`. That drops every future
of the app, since it is not known which one it was, and the app goes on with
its next message. Dropping the runtime drops its futures too.

`ui-web` resumes them when the page answers an awaited call
([`js::call_async`, `js::fetch_async`](../ui-web/README.md#call-javascript-with-typed-answers)).
`ui-live` does not push a frame when one completes: its message waits for
the next event of that session that a listener handles.

`App::on_event_async` with `Runtime::event_at_async` is the other form, for
a caller that polls the dispatch itself. Its handler borrows the state, so
nothing can be drawn or handled until it completes, and no renderer uses it.

When driven by a caller, bubbling, cancellation, follow-up messages, the
`MAX_MESSAGES` budget and the single final diff are the same as for
`event_at`. `event_at` remains the synchronous entry point; async dispatch
does not change its behavior.

## Controlled forms

Keep a [`Form`](src/forms.rs) in app state. Give each form a distinct id
without spaces or colons. Each control has a name, label and initial value.
A radio group shares one name and one signal. Selects and radios take
(value, label) pairs. An empty radio value means no selection, so radio
choices cannot use an empty value. Select choices may use one.

```rust
use ui_state::events::{Control, Event};
use ui_state::forms::{Errors, Form, Input, Value};

let mut form = Form::new("contact", [
    ("name", "Name", Input::Text("")),
    ("reply", "Request a reply", Input::Checkbox(false)),
]).unwrap().validate_with(
    |name, value| match (name, value) {
        ("name", Value::Text(s)) if s.trim().is_empty() => Some("Enter a name".into()),
        _ => None,
    },
    |_| Errors::new(),
);

let mut control = Control::default();
form.handle("contact:name", Event::Input { value: "Li" }, &mut control);
let values = form.handle("contact", Event::Submit, &mut control).unwrap();
assert_eq!(values["name"], Value::Text("Li".into()));
assert_eq!(values["reply"], Value::Checked(false));
assert!(control.default_prevented());
```

In `App::view`, append a submit button to `form.node()?`. In
`App::on_event`, pass the listener name, event and control to `handle`.
It prevents navigation for this form and returns a snapshot only on
a valid submit. The [profile example](../ui-web/examples/profile.rs)
uses all five controls and checks a rule across two fields.

`validate_with` is optional. The first function checks each field. The
second receives all values and returns errors keyed by field name.
Both run on a change and on submit. A field's own error takes priority.
An empty key gives a form-wide error. The view links field errors with
`aria-describedby` and renders each message as text.

`get` reads without subscribing. Use `read`, `take_woken` and `unsubscribe`
as with signals. A programmatic `set` rejects a wrong type or unknown
choice. Text inputs accept one line and text areas use LF line endings.

## Async actions

Call `start` from a button handler. Rendering or subscribing does not
start a task. Use `Policy::CancelPrevious` for a search where only the
last request matters, or `Policy::Queue` to run writes one at a time
in the order they arrived.

```rust
use std::task::{Context, Waker};
use ui_state::action::{Action, Policy, State};

let mut save = Action::new(Policy::Queue, |id: u32| async move {
    Ok::<_, ()>(id)
});
assert_eq!(save.read(7), &State::Idle);
save.start(1);
save.start(2);
assert_eq!(save.take_woken(), [7]);
assert_eq!(save.read(7), &State::Pending);
let mut task = Context::from_waker(Waker::noop());
assert_eq!(*save.poll(&mut task).unwrap(), State::Done(1));
assert_eq!(save.state(), &State::Pending);
assert_eq!(*save.poll(&mut task).unwrap(), State::Done(2));
assert_eq!(save.take_woken(), [7]);
```

The example drives two immediate results by hand. For I/O, poll after
starting and when the renderer's waker fires. A poll can return one
`Done` or `Failed` snapshot. A queue returns intermediate results this
way, then wakes the renderer to poll the next task. The button stays
pending until the queue drains. Read again after each signal wake and
unsubscribe a reader that leaves.

A queue retains each waiting input. Bound submissions in the handler
when needed. Cancellation drops the future, so an I/O adapter must
release its operation on drop. A write already sent may still take effect.

## Error boundaries

Keep one `Boundary` in app state for each subtree that can fail independently.
Return a `Failure` at the component that detects the error and propagate it
with `?`. A parent can call `view` on the nearest boundary to supply a fallback.

```rust
use ui::element::{BuildError, Element, Node};
use ui_state::boundary::{Boundary, Failure};

fn badge(tag: &str) -> Result<Element, Failure<BuildError>> {
    Node::new(tag).map(Element::node).map_err(|error| Failure {
        component: "Badge",
        error,
    })
}

let mut panel = Boundary::new(|| badge("bad tag"));
let fallback = panel.view(|failure| Element::text(failure.component));
assert_eq!(fallback, Element::text("Badge"));
panel.retry(|| badge("span"));
assert_eq!(panel.view(|_| Element::text("failed")), badge("span").unwrap());
```

In `App::update`, call `refresh` when the subtree's inputs change. A failed
child waits for `retry`, so ordinary updates to siblings never retry it. The
fallback can return a button with `data-on-click="retry"` and the app can
handle the event by calling `retry` with the latest inputs. The
[page test](src/tests/boundary.rs) applies the resulting patches.
Boundaries handle explicit render errors. Panics still propagate.

## Memos and effects

Keep a `Reactive<T>` with the component that owns the signals. A memo caches
a calculation. An effect runs after the renderer has applied the view. Both
subscribe to what they read on each run, so switching branches changes which
inputs can wake them.

```rust
use ui_state::reactive::Reactive;

let mut ui = Reactive::new();
let level = ui.signal(40);
let lit = ui.memo(move |cx| i32::from(*cx.read(level).unwrap() >= 50));
let lamp = ui.effect(move |cx| {
    let on = *cx.read(lit).unwrap() == 1;
    println!("lamp on = {on}");
    Some(Box::new(|| println!("disconnect lamp")))
});

ui.after_apply().unwrap(); // after mounting the first view
ui.set(level, 45).unwrap();
ui.after_apply().unwrap(); // still below 50, so the effect stays asleep
ui.set(level, 60).unwrap();
ui.after_apply().unwrap(); // clean up, then turn the lamp on
ui.remove_effect(lamp);    // disconnect once more
```

- Keep handles with their graph. A read from the wrong graph returns `None`,
  a write returns `Error::UnknownSignal` and removing a foreign effect returns
  `false`. Each store gets a unique ID at creation. Updates stay local.
- A memo may read sources and earlier memos. A forward reference returns
  `None`. The output is read-only. `set` settles affected memos in creation
  order, so `peek` sees the new result immediately.
- Call `after_apply` after the initial mount and after applying each set of
  patches. It runs pending effects in registration order. Changes before a
  run coalesce. Removing an effect cancels a pending run. Dropping the graph
  runs any remaining cleanups.
- An effect can queue writes with `cx.set`. Reads still see the values from
  the start of that callback. Its writes land together, last value per signal,
  and can wake other effects in this call.
- A write back to an input returns `Error::Cycle`. The check follows memo
  inputs and all current writers in this `after_apply` call, including
  writes of an unchanged value. If a callback fails, none of its signal
  writes land. Earlier writes stand. Unrun effects remain pending, and
  the failed effect can run again when an input changes.
- A call stops at `MAX_EFFECT_RUNS` with `Error::Runaway` if work remains.
  The limit bounds the number of callbacks, not the work inside each one.

## Async resources

A component keeps a `Resource` for a load that depends on signals or memos.
Read those inputs when building the future. The graph records those reads
and starts the replacement after the next view update.

```rust
use std::task::{Context, Waker};
use ui_state::reactive::Reactive;
use ui_state::resource::State;

let mut ui = Reactive::new();
let id = ui.signal(1);
let mut profile = ui.resource(move |cx| {
    let user = *cx.read(id).unwrap();
    async move { Ok::<_, ()>(format!("User {user}")) }
});
let mut task = Context::from_waker(Waker::noop());
ui.after_apply().unwrap();
ui.set(id, 2).unwrap();
assert!(profile.is_pending(&ui));
ui.after_apply().unwrap();
assert!(profile.poll(&ui, &mut task));
assert_eq!(*profile.state(&ui), State::Ready("User 2".to_owned()));
```

The example completes immediately. For I/O pass the renderer's task
context so the future can wake it. Poll after `after_apply` and on wake.
A `true` return means the view can read a new `Ready` or `Failed` snapshot.
A changed input hides the old result immediately. If effects can write a
load's inputs during `after_apply`, also compare `is_pending` before and
after that call. Redraw on a transition to pending even if no task has
finished.

Dropping the resource cancels its future and the next flush detaches
its effect. Dropping the graph cancels outstanding loads too. Cancellation
drops the future, so the I/O adapter must release its operation on drop.

## Shared answers

A `Resource` belongs to one component. When several components show the same
data, keep one `Queries` in the app's state: they share one request and one
answer by key.

```rust
use std::task::{Context, Waker};
use ui_state::action::{Action, Policy};
use ui_state::query::Queries;

let mut names = Queries::new(|id: &u32| {
    let id = *id;
    async move { Ok::<_, &str>(format!("User {id}")) }
});
let mut task = Context::from_waker(Waker::noop());
assert!(names.read(&7, 1).loading);
names.read(&7, 2); // the same key: no second request
assert!(names.poll(&mut task));
assert_eq!(names.take_woken(), [1, 2]);

let mut rename = Action::new(Policy::Queue, |_name: String| async { Err::<(), _>("not allowed") });
let change = names.change(&7, |_| "Ann".to_owned());
rename.start("Ann".to_owned());
assert_eq!(*names.read(&7, 1).value.unwrap(), "Ann");
let result = rename.poll(&mut task).unwrap();
assert!(names.settle(change, &result).is_none());
assert_eq!(*names.read(&7, 1).value.unwrap(), "User 7");
```

After a write that another key depends on, call `invalidate(&key)` or
`invalidate_where`. A key on screen is loaded again at once, with the old value
shown and `loading` set. Any other key is loaded when somebody reads it.
A failed load keeps the old value beside the error, and is not tried again
until `invalidate`.

A change stays on screen until it is settled, so settle each one, and call
`refuse` for an action you cancelled. With `Policy::Queue` the results come in
the order of the starts, so keep the open changes in a queue. A change is applied
again to each new answer, which may contain it already: set a value, do not add
to one. Call `unsubscribe` for a component that leaves, and `forget_unused`
now and then in an app with many keys. Answers do not grow old by themselves
and are not kept across a page load.

## Shared context

Keep a `Context` alongside the component tree. Children inherit the current
scope. A provider creates a new scope for its subtree, leaving its siblings
alone. A missing value returns `Missing` with the type's name.

```rust
use ui_state::context::Context;
use ui_state::reactive::Reactive;
use ui_state::signals::Signal;

let mut ui = Reactive::new();
let count = ui.signal(2);
let page = Context::new().provide(count);
let panel = page.provide("Inbox");
let total = *panel.get::<Signal>().unwrap();
let doubled = ui.memo(move |cx| 2 * cx.read(total).unwrap());
ui.set(count, 3).unwrap();
assert_eq!(ui.peek(doubled), Some(&6));
```

Looking up a signal gives its handle. Read it through `cx.read` in the same
graph to subscribe. To provide two signals in one scope, give them distinct
types such as `struct Count(Signal)` and `struct Limit(Signal)`.

## Translations

Keep `Translations` in app state. It combines [`ui::i18n::Catalog`](../ui/src/i18n.rs)
with a locale signal. The pure catalog and the low-level signal API are separate
concerns:

```rust
use ui::i18n::Catalog;
use ui_state::i18n::Translations;
use ui_state::signals::Reader;

let catalog = Catalog::new("en")
    .with("en", "title", "Welcome")
    .with("fr", "title", "Bienvenue");
let mut messages = Translations::new(catalog, "en");
let reader: Reader = 1; // a low-level test id, not a Scope::reader
assert_eq!(messages.read_text("title", reader), "Welcome");
messages.set_locale("fr");
assert_eq!(messages.take_woken(), [reader]);
assert_eq!(messages.read_text("title", reader), "Bienvenue");
```

`get` and `read` return `Option<&str>` when a message is missing;
`text` and `read_text` use the key itself as the last resort. `get` and `text`
do not subscribe. The example uses a numeric `Reader` to test only the signal
API. `Scope::reader()` returns a `Reader`, but `Scope::get` returns `&T`,
while `read` and `read_text` require `&mut self`. The translation tests do
not exercise the complete `Scope::reader` → `take_woken` → `Tree::wake`
path or prove a component rerender.

`set_locale` normalizes the locale before comparing and storing it, so
equivalent spellings do not wake readers, and `unsubscribe` forgets a reader
that leaves. `App::view` has the same `&State` constraint; with a plain
`Translations` state, use `get` or `text` for untracked reads. The test `an_app_renders_translations_and_fallbacks_when_locale_changes`
covers only that Runtime/HTML path. The tests
`locale_reads_subscribe_and_wake_only_their_readers` and
`locale_is_normalized_at_entry` cover numeric-reader wake/reread at signal
level, not component integration.

`plural` and `read_plural` give the form of a counted message that the current
locale uses. `format` and `format_plural` also fill the message's
placeholders, and `read_format` and `read_format_plural` subscribe as well.
`choose_locale` changes to the first of the user's languages
that the catalog has, and `direction` says which way it is written, for the
page's `dir`; [ui's README](../ui/README.md#plural-forms-and-the-users-languages)
has the rules. In a browser, [`ui_web::languages()`](../ui-web/README.md#the-users-languages)
gives that list.

## Props, callbacks and pure children

What a parent hands a child, from one render to the next
([#310](https://github.com/openrattleorg/rattle/issues/310),
[#311](https://github.com/openrattleorg/rattle/issues/311)):

```rust
use ui_state::props::{Callback, Prop, Pure};

// A plain prop that hooks follow: kept across renders, given each value.
let prop = Prop::new(&mut graph, 1);
let tenfold = graph.memo(move |cx| cx.read(prop.signal()).copied().unwrap_or(0) * 10);
prop.receive(&mut graph, 2)?; // true: the memo reruns
prop.receive(&mut graph, 2)?; // false: equal (==), nothing reruns

// A callback the parent keeps, with a new body each render.
let count = state.count;
on_click.update(move |_| save(count));
let button = child.render(("Save".to_string(), on_click.clone()), |(label, _)| view(label));
```

`Prop::receive` writes the prop's signal only when the new value differs
(`!=`), so a memo or effect that reads it reruns only then.

A `Callback`'s clones are the same callback and compare equal; two made
apart never do. The parent keeps one and calls `update` each render, so
the child's props stay equal while a call runs the latest body, with the
values that render captured. A body may call or update its own callback.

`Pure` keeps a child's view and builds it again only when its props
differ from the last ones. With a stable callback among them, a parent
that reruns leaves the child alone; with a new callback each render, the
child reruns each time.

## Resize and visibility observers

An element reports when its size changes and when it enters or leaves the
viewport, for lazy loading and responsive layouts without polling
([#318](https://github.com/openrattleorg/rattle/issues/318)):

```rust
use ui_state::observe::Observers;

let _width = observers.on_resize(panel.id(), move |size| set_columns(size.width));
let _lazy = observers.on_visibility(image.id(), 0.5, move |seen| if seen.visible { load() });

// The renderer, after each layout and scroll:
observers.layout(id, rect);        // page coordinates
observers.viewport(visible_area);  // a scroll moves it
observers.flush();                 // delivers what changed
```

Each watch first hears where its element starts (its size; whether it
shows, once there is a viewport), then once per change. A move that keeps
the size is no resize, and a scroll that keeps an element on the same side
of its threshold is no visibility event. A threshold of 0 means any part
showing; an edge that only touches the viewport shows nothing. After
`remove` the element's next layout is heard afresh. Dropping the returned
`Subscription` ends the watch.

## Mounted elements

A component reads an element's size and position, scrolls it and focuses
it through a handle
([#317](https://github.com/openrattleorg/rattle/issues/317)):

```rust
use ui_state::mounted::{Align, ElementRef, Scroll};

let input = ElementRef::new(); // give a clone to the renderer with the element
// Once it mounts:
if let Some(handle) = input.get() {
    handle.focus().await?;
    handle.scroll(Scroll::IntoView(Align::Nearest)).await?;
    let rect = handle.rect().await?; // x, y, width, height in the viewport
}
```

Every call is async and works on any renderer: it becomes a `Request` on
the renderer's `Bridge`, which it takes with `take()` and answers from the
DOM, its native views or a test fake. The renderer calls `attach` when
the element is in place and `detach` when it is gone.

No call waits forever. After `detach`, a kept handle and any request still
queued for that element answer `Failure::Unmounted`; a request the renderer
drops, or a bridge that goes away, answers `Failure::Dropped`; and the
renderer can answer `Unsupported` (focus on a label) or `Host(reason)`.

## Coroutines

A long-running task that belongs to one component: a timer, a socket
listener, a sync loop
([#308](https://github.com/openrattleorg/rattle/issues/308)):

```rust
use ui_state::coroutine::Coroutine;

enum Message { Tick, Reset }

let count = graph.signal(0);
let mut task = Coroutine::start(move |mut inbox, writer| async move {
    let mut ticks = 0;
    loop {
        match inbox.next().await {
            Message::Tick => ticks += 1,
            Message::Reset => ticks = 0,
        }
        writer.set(count, ticks);
    }
});
let clock = task.handle(); // give clones to a timer or other components
clock.send(Message::Tick).ok();

// Each frame: run the task until it waits, then land its writes.
task.poll(&mut cx);
task.apply(&mut graph)?;
```

The renderer polls with its own task context, as for a resource; a message
wakes the waker it passed. Writes queue until `apply`, so they land between
renders, never inside one.

Removing the component drops its `Coroutine`, which cancels the task: the
future is dropped, `Handle::send` gives the message back, a `Writer` (even
one the task stored elsewhere) returns false, and writes not yet applied
are thrown away. A handle does not keep the task alive.

## Global signals

A global is declared once, as a `static`, and used from any component with
no context or props ([#307](https://github.com/openrattleorg/rattle/issues/307)):

```rust
use ui_state::globals::{Global, Globals};

static COUNT: Global<i64> = Global::signal(|| 0);
static DOUBLE: Global<i64> = Global::memo(|app| {
    let count = app.signal(&COUNT)?;
    Ok(app.reactive().memo(move |cx| cx.read(count).copied().unwrap_or(0) * 2))
});

let mut app = Globals::new();         // one per app instance, or per server request
app.set(&COUNT, 4).unwrap();
assert_eq!(app.get(&DOUBLE), Ok(&8));
assert_eq!(Globals::new().get(&COUNT), Ok(&0)); // another app has its own copy
```

The declaration holds no state: it says how to make the first value, or
how to make a memo from other globals. Each app's `Globals` makes its copy
on first use, so two apps, or two requests rendered on one server, never
share a value. A memo is read only (`Error::ReadOnly`), and a memo whose
making needs itself is `Cycle`. Use a `static`, not a `const`: a global is
known by its address.

## Keyed rows

Keep a `Keyed<S>` in the app state. In `update`, call `sync` with the
display order. The constructor runs only for new keys. Removing a key drops
its state. In `view`, give each row the same key so the renderer moves it.

```rust
use ui::element::{Element, Node};
use ui_state::keyed::Keyed;

let mut drafts = Keyed::default();
drafts.sync(["a", "b"], |_| String::new()).unwrap();
drafts.get_mut("a").unwrap().push_str("in progress");
drafts.sync(["b", "a"], |_| String::new()).unwrap();
let fields = drafts.rows().map(|(key, draft)| {
    let input = Node::new("input").unwrap().key(key).attr("value", draft).unwrap();
    Element::node(input)
});
let form = Node::new("form").unwrap().with_children(fields).unwrap();
assert_eq!(form.children().len(), 2);
assert_eq!(drafts.rows().last().unwrap().1, "in progress");
```

## Stores

A `Store<V>` holds one tree of state: structs of named fields, keyed lists
of items, and values at the leaves. Every leaf and every list has a signal
of its own, so a component that shows one todo's title is woken when that
title changes, and not when another todo is ticked or the list is reordered.
A `Path` names one node and keeps naming it when its item moves; once the
item is removed, the path reads nothing.

```rust
use ui_state::stores::{Store, Tree};

let todo = |title: &str| Tree::Fields(vec![
    ("title".into(), Tree::Leaf(title.to_string())),
    ("done".into(), Tree::Leaf("no".to_string())),
]);
let (mut store, todos) = Store::new(Tree::List(vec![("a".into(), todo("milk"))])).unwrap();
let a = store.item(todos, "a").unwrap();
let done = store.field(a, "done").unwrap();
store.items(todos, 1);            // reader 1 shows the list
store.get(done, 2);               // reader 2 shows a's checkbox
store.set(done, "yes".into()).unwrap();
assert_eq!(store.take_woken(), vec![2]);
store.push(todos, "b", todo("eggs")).unwrap();
assert_eq!(store.take_woken(), vec![1]);
```

`move_to` and `remove` wake the list's readers only; `remove` gives the item
back as a `Tree`, and `snapshot` copies any subtree, for rendering on the
server or saving. A key twice in one list is refused, and a refused change
changes nothing.

## Suspense

Read resource snapshots inside a view that returns `Poll<Element>`. The
first pending read returns from the view. Loads start in `after_apply`,
so the other resources can still make progress. The nearest `suspense`
call supplies a placeholder. Settled errors reach the component. Keep
resources in the owning component while it waits. Removing the owner
drops its resources and cancels its pending loads.

```rust
use std::task::{Poll, ready};
use ui::element::Element;
use ui_state::resource::State;
use ui_state::suspense::suspense;

fn product(name: &State<String, ()>, price: &State<u32, ()>) -> Poll<Element> {
    let name = ready!(name.settled());
    let price = ready!(price.settled());
    Poll::Ready(match (name, price) {
        (Ok(name), Ok(price)) => Element::text(&format!("{name} costs {price}")),
        _ => Element::text("Unavailable"),
    })
}
let item = product(&State::Ready("Tea".into()), &State::Pending);
let view = suspense(item, || Element::text("Loading"));
assert_eq!(view, Element::text("Loading"));
```

For server rendering, `Region::shell` returns the initial HTML. If it
also returns a region, call `region.resume(|| product(...))` on each
wake. Send the returned HTML as a piece of the response. Each ready region
emits a single template, even if a different region is still waiting.
The browser host is responsible for replacing the matching placeholder
and hydrating the fragment. Give each region a unique name within the page.

For a nested slot, use `Region::element` to get an ordinary child for
the parent view. Wrapping a serialized shell in `Element::text` would
escape the marker. Send the child's template once its parent is in the
page, or buffer it in the browser until that marker appears. The
placeholder is a `div`, so choose a parent that accepts flow content.

## Mount and destroy hooks

Keep a `Lifecycle` with the component across renders. Use the same key for
the same child, including when siblings move. Each phase visits children
before their parent.

```rust
use ui_state::lifecycle::Lifecycle;

let mut page = Lifecycle::new(|| {}, || {}, || {});
page.child("chart", || Lifecycle::new(
    || println!("mount chart"),
    || println!("chart element is ready"),
    || println!("destroy chart"),
));

page.mount();
// The renderer applies the view here.
page.after_apply();
page.remove_child("chart");
```

Call `mount` before each update and `after_apply` only after the view is
in place. Rerendering a live child leaves its hooks alone. Call
`remove_child` when a child leaves, or drop the root to remove the
entire tree. Removal cancels any pending ready hook. Only mounted
components get a destroy call.

## Typed routes

Implement `Route` on a page enum. In the [example](src/tests/router/pages.rs),
`["blog", id]` parses the second segment as a `u32` for `Page::Post`.
`Location::parse` accepts rooted paths. Routes ignore the query and fragment
unless they implement `with_params`. Unknown paths go to `Route::not_found`.
A route whose page cannot be shown (a deleted post, a page the visitor may
not see) overrides `render` to return a `PageError` with a status from 400
to 599, and `error_view` to draw its own error page. `Location::page` gives
the status and the page: 200, 404 for the not-found page, or the error's
status. [`ui-server`](../ui-server/README.md) answers requests with it.

Place `pages.rs` beside this example:

```rust
use std::num::NonZeroU32;
use ui_state::router::{History, Location, ParamError, Params, Route, href};
mod pages;
use pages::Page;

fn main() {
    let mut history = History::new("/");
    let link = href(&Page::Post(42)).unwrap();
    assert_eq!(link, "/blog/42");
    history.push(Page::Post(42)).unwrap();
    assert_eq!(history.current(), &Location::parse(&link));
    assert!(history.back());
    assert_eq!(history.current().view(), Page::Home.view());

    let search = Page::Search {
        q: Some("R&D +".into()),
        page: NonZeroU32::new(2),
        anchor: Some("a#b".into()),
    };
    let link = href(&search).unwrap();
    assert_eq!(link, "/search?q=R%26D%20%2B&page=2#a%23b");
    assert_eq!(Location::try_parse(&link), Ok(Location::Page(search)));
    assert_eq!(
        Location::<Page>::try_parse("/search?page=abc"),
        Err(ParamError::Query("page".into()))
    );
}
```

Give `segments` the original text. `href` escapes each segment and checks
that the resulting path selects the same variant and values. For example,
`Tag("new")` would select `NewTag`, so the link is refused. Empty segments
and the browser's special `.` and `..` segments are also refused.

In `with_params`, read `params.query("page")?` and `params.fragment()?`.
The field type selects the `FromStr` parser. A missing field gives `None`.
For a string, `?q=` and a trailing `#` give empty strings. Each query lookup
rejects malformed or empty names and duplicate values for the requested
name after decoding. Unrequested values are ignored. A raw `+` means a space
in the query and a literal plus in a path or fragment.

Return unescaped names and values from `Route::query` and `Route::fragment`
to build links. Use `Location::try_parse` to show a specific parameter
error. `Location::parse` and `History::new` use the not-found page for
that path on error.

For the web, use [`browserHistory`](browser/history.js) instead of keeping
a second history in memory. It calls your renderer with `location.pathname`
on startup, on `push(path)` with a path from `href`, and on each `popstate`.
Use `browserHistory(render, {parameters: true})` to include the query
and fragment in both the links it accepts and the URLs it renders.
`back()` and `forward()` request browser navigation. Call `dispose()` when
the app leaves.

### Links, navigation and redirects

`links::link(&route, text)` draws `<a href>` to a typed route. On a click,
a renderer calls `history.follow(&anchor, click)`: when it returns true the
app navigated, so the renderer prevents the browser's own page load. It
returns false, and the browser acts as usual, for another site (`https:`,
`//host`, `mailto:`), an in-page `#fragment`, a relative path, a click with
Ctrl, Cmd, Shift or Alt or a button other than the main one, and a link with
a `target` other than `_self`, `download` or `rel="external"`.

Code navigates with `history.navigate("/post/7")`, `push(route)`,
`replace(route)`, `back()` and `forward()`; `urls()` lists the entries and
the current one. A route redirects by returning another from
`Route::redirect`: navigation lands on where the chain ends, and only that
goes into history. More than `MAX_REDIRECTS` (8) hops is a loop, which is
`BadLink` and changes nothing. On the server, `ui-server` answers a
redirecting route with 302 to the same place.

### Scroll position

`history.remember_scroll(x, y)` keeps the current entry's offset; a
renderer calls it as the page scrolls, or at least before it leaves. After
showing an entry it asks `history.scroll()` where to go: `At { x, y }` for
an entry that was left (back, forward), else `Fragment(id)` for a page
whose route has a fragment, else `Top`. A new page, and one put in place of
another with `replace`, has no offset of its own.

### Nested layouts

Pages that share a frame, such as a header and a sidebar for everything
under `/docs`, name it in `Route::layouts`, outermost first:

```rust
fn layouts(&self) -> Vec<Layout> {
    match self {
        Page::Docs(_) => vec![site(), docs()],  // both hold one `outlet()`
        Page::Account => vec![site()],
        Page::Home => vec![],
    }
}
```

`Location::page` draws the page, or the route's error page, in place of
the innermost layout's `outlet()`, that one inside the next, and so on. A
layout without exactly one outlet is a 500 that names it. Going between
two docs pages leaves the layouts' nodes equal, so a diff only touches
what is in the outlet. For hooks, a renderer keeps one `Frames` and calls
`frames.show(&names, build, page)` with `location.layout_names()` on each
page: the layouts it shares with the shown page, counted from the outside,
keep their lifecycle; the rest go, innermost first, and new ones are built
with `build(name)`. A layout is the same only at the same depth: `docs`
inside `site` is not `docs` alone.

For direct visits and reloads, serve the app's HTML at page paths such
as `/blog/42`. Unknown page paths also need that HTML to show the app's
not-found view. Keep API and static asset requests separate. Relative
script and Wasm URLs depend on the page path or the document's `<base>`.

The [browser test](browser/test.html) feeds those paths to
the [WebAssembly example](browser/example.rs). Run it with Chrome or
Chromium (set `CHROME` to the executable if needed) and the
`wasm32-unknown-unknown` Rust target:

```sh
python3 -B stack/ui-state/browser/test.py
```

## Sorted views

Show a list in another order without changing or cloning it.

```rust
use std::cmp::Reverse;
use ui_state::signals::Signals;

let mut signals = Signals::new();
let scores = signals.create(vec![("Ada", 3), ("Bob", 5), ("Cy", 3)]);

let best = signals.read_sorted_by_key(scores, 7, |&(_, score)| Reverse(score)).unwrap();
assert_eq!(best, [&("Bob", 5), &("Ada", 3), &("Cy", 3)]); // ties keep the list's order
assert_eq!(signals.peek(scores).unwrap()[0], ("Ada", 3)); // the list is as it was

signals.set(scores, vec![("Di", 1)]).unwrap();
assert_eq!(signals.take_woken(), [7]);
```

The result borrows the items, and the key may borrow from an item too, as in
`|task| task.name.as_str()`. Each call sorts the current list, so call it
once per render. `peek_sorted_by_key` does the same without subscribing.

## After suspense resolves

Keep one `Suspense` for the page. Pass a boundary down to the components
it surrounds. In a component, `cx.suspense(above)` keeps a nested boundary
across renders. Call `show` on every render of that boundary, then call
`page.after_apply()` only after the renderer successfully applies the view.

```rust
use std::task::Poll;
use ui::element::Element;
use ui_state::components::{Scope, Tree};
use ui_state::suspense::Suspense;
use ui::render::render_to_string;

let page = Suspense::new();
let panel = page.nested();
let mut tree = Tree::new();
let rendered = tree.render(|above: &Suspense, cx: &mut Scope| {
    cx.after_suspense_resolved(above, || println!("panel ready"));
    Element::text("details")
}, panel.clone());

let loading = panel.show(Poll::Pending, || Element::text("loading"));
assert_eq!(render_to_string(&loading), "loading");
assert_eq!(page.after_apply(), 0);
let ready = panel.show(Poll::Ready(rendered.view), || Element::text("loading"));
assert_eq!(render_to_string(&ready), "details");
assert_eq!(page.after_apply(), 1);
assert_eq!(page.after_apply(), 0);
```

Call the hook in the same order each render. It runs once per mount, after
all boundaries above the component settle. An error displayed by the view
counts as settled. Unrelated panels can still be loading. Removing the
component cancels a waiting callback.

## Root context

Any component can provide a value for the whole app. `find` returns an `Rc`,
so the value can be shared without implementing `Clone`.

```rust
use ui::element::Element;
use ui_state::components::{Scope, Tree};

struct Notice(&'static str);

fn save_button(_: &(), cx: &mut Scope) -> Element {
    cx.context().provide_root(Notice("saved"));
    Element::text("Save")
}

let mut tree = Tree::new();
tree.render(save_button, ());
assert_eq!(tree.context().find::<Notice>().unwrap().0, "saved");
assert!(Tree::new().context().find::<Notice>().is_err()); // another app
```

- `find` returns the nearest ancestor's value, or else the root's. `get`
  borrows and searches only ancestors, as before.
- Scopes made with `cx.context().provide(value)` share the tree's root
  values. A separate `Context::new()` does not.
- `provide_root` replaces the last value of that type. To provide it once,
  check `find::<T>().is_err()` first.
- Providing wakes no one. A component that already looked sees the value on
  its next run. For a value that changes, provide a signal.
- A root value that holds a `Context` of its own app keeps the app's values
  alive until it is replaced.

## Selectors

If every row of a list reads a "selected id" signal, each new selection
reruns every row. With a `Selector`, a row asks only about its own key.

```rust
use ui_state::selector::Selector;

let mut selected = Selector::new(1);
for id in 0..10_000 {
    selected.read(&id, id); // in a row: selected.read(&props.id, cx.reader())
}
selected.set(9_000);
assert_eq!(selected.take_woken(), [1, 9_000]);
assert!(selected.read(&9_000, 9_000)); // read again to stay subscribed
```

Between renders, pass the woken readers on with
`tree.wake(selected.take_woken())`. After each render, call `unsubscribe`
for every reader in `Rendered::dropped`. A row that stays but gets another
key calls `unsubscribe(cx.reader())` before it reads, or it is still woken
for the old key too. Where nothing may be selected, use an `Option` key such as
`Selector::new(None::<u32>)`.

## Mapped signals

Give a component one field of a signal, without the rest and without the
means to write it.

```rust
use ui_state::mapped::Mapped;
use ui_state::signals::Signals;

struct User { name: String, visits: u32 }

let mut signals = Signals::new();
let user = signals.create(User { name: "Ada".into(), visits: 1 });
let name = Mapped::new(user, |user: &User| user.name.as_str());

assert_eq!(name.read(&mut signals, 7), Some("Ada")); // borrowed, not cloned
signals.update(user, |old| User { name: "Grace".into(), visits: old.visits }).unwrap();
assert_eq!(signals.take_woken(), [7]);
assert_eq!(name.peek(&signals), Some("Grace"));
```

A `Mapped<User, str>` is `Copy` and compares equal to its copies, so it
works as a prop. The function that picks the part captures nothing. A view
tracks the whole parent. A write that leaves the field equal still wakes its
readers. To be woken by one field alone, use a memo or a `Store`. Once the
parent is dropped, or in another `Signals`, a view reads `None`.

## Writes during a render

A component that writes a signal while it renders can wake itself, or leave
a component that already rendered with an old value. In a debug build each
such write logs a warning to the attached `devtools` sinks. The write still
happens.

```rust
use std::cell::RefCell;
use ui::element::Element;
use ui_state::components::{Scope, Tree};
use ui_state::devtools::{self, Memory};
use ui_state::signals::{Signal, Signals};

thread_local! {
    static STORE: RefCell<Signals<u32>> = RefCell::new(Signals::new());
}

fn counter(count: &Signal, _: &mut Scope) -> Element {
    STORE.with_borrow_mut(|store| store.set(*count, 1)).unwrap(); // the mistake
    Element::text("counter")
}

let warnings = Memory::new(); // or Terminal(std::io::stderr())
devtools::attach(warnings.clone());
let count = STORE.with_borrow_mut(|store| store.create(0));
Tree::new().render(counter, count);
if cfg!(debug_assertions) {
    assert_eq!(warnings.records()[0].source, "/counter");
}
```

Write the signal in an event handler or an effect instead. `Prop::receive`
belongs in a render and does not warn. A write through `Reactive` warns once
for the source, even if several memos update. Builds without
`debug_assertions` omit the warning.

## Timers

Keep one `Timers` per app, in its state, and return it from `App::timers`. A
web page (`ui-web`) and a macOS window (`ui-desktop`) then run the timers and
draw the app again after each tick. Without `App::timers` no timer runs.
[The stopwatch](../ui-web/examples/stopwatch.rs) is a whole app. `ui-live`,
`ui-server` and `ui-terminal` don't run timers yet.

A late interval ticks once and keeps its original schedule. Browsers slow the
timers of a page that is out of sight, so don't measure time by counting ticks.

A renderer calls `Runtime::set_now` before each event, `Runtime::tick` when a
timer is due, and `Runtime::wait` after both to learn when that is. Outside an
app, `Timers::advance` and `next_deadline` do the same:

```rust
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use ui::element::Element;
use ui_state::components::{Scope, Tree};
use ui_state::timers::Timers;

let timers = Timers::new();
let ticks = Rc::new(Cell::new(0));
let count = ticks.clone();
let mut tree = Tree::new();
tree.render(move |clock: &Timers, cx: &mut Scope| {
    let count = count.clone();
    cx.interval(clock, Duration::from_secs(1), move || count.set(count.get() + 1));
    Element::text("running")
}, timers.clone());

assert_eq!(timers.advance(Duration::from_secs(1)), 1);
assert_eq!(ticks.get(), 1);
drop(tree);
assert!(timers.next_deadline().is_none());
```

Use `cx.timeout` for a single call. Call the hooks in the same order on
each render. A new clock or delay restarts a timer. Otherwise the callback
sees the latest props and a completed timeout stays finished. Removing the
component cancels its timers. A zero wait is due on the next `advance`.

## Springs and keyframes

A `Motion` is one number that moves: a place, a size, an opacity. The view
reads `value()` as it reads any other state. Hand each frame of the screen
to `advance`, which says whether another one is needed.

```rust
use ui_state::motion::{Ease, Frame, Keyframes, Motion, Spring};

let mut left = Motion::new(0.0);
left.spring_to(300.0, Spring::new(120.0, 9.0).unwrap());
left.advance(Frame { ms: 16.0, reduced: false });
assert!(left.value() > 0.0 && left.is_moving());

// It goes on from where it is, at the speed it has.
left.spring_to(0.0, Spring::new(120.0, 22.0).unwrap());
while left.advance(Frame { ms: 16.0, reduced: false }) {}
assert_eq!(left.value(), 0.0);

let shake = Keyframes::new().to(20.0, 80, Ease::Out).to(-20.0, 160, Ease::InOut).to(0.0, 80, Ease::In);
left.play(shake);

// For a person who asks for less motion it is at the end at once.
assert!(!left.advance(Frame { ms: 0.0, reduced: true }));
```

The first number of a `Spring` is its pull and the second its brake. With a
brake under twice the square root of the pull it swings past the target.
The place depends on the time alone, so a slow screen or a page that was
hidden ends in the same place. On a page the frames come from
[`ui_web::frames`](../ui-web/README.md#move-things-from-code).

## Headless tests

`testing::Screen` runs an app with no browser. It finds what a person
would, by role and accessible name, by text, or by an attribute such as a
test id, and acts on it; each action applies the patches that come back,
as a renderer does, and fails if they don't give the app's view. Finding
none or several is an error, a hidden element is not found, and a
disabled control takes no click.

```rust
use ui::a11y::Role;
use ui_state::testing::{by_role, by_text, Screen};

#[test]
fn adding_an_item_shows_it() {
    let mut screen = Screen::<Todo>::new(Todo::default());
    screen.type_into(&by_role(Role::TextBox, "New item"), "tea").unwrap();
    screen.click(&by_role(Role::Button, "Add")).unwrap();
    assert!(screen.find(&by_text("tea")).is_ok());
    assert!(screen.find(&by_text("1 left")).is_ok());
    screen.click(&by_role(Role::Button, "Remove tea")).unwrap();
    assert!(screen.find(&by_text("tea")).is_err());
}
```

The whole app is in `src/tests/testing.rs`. `fire` sends any typed event
to a path, and `send` a message, for what a person can't do by hand.

## Run the tests

```sh
stack/test.sh ui-state
```

## Developer tools

```rust
use ui_state::devtools::{self, Level, Terminal};

devtools::attach(Terminal(std::io::stderr()));
devtools::log(Level::Warn, "cart", || format!("{n} items"));
// stderr: "warn  cart: 3 items"
```

A page host adds its own sink for the browser console. `overlay(&problems)`
gives the element to show over the app when the build fails, and
`inspector(&tree.outline(), &signals.census())` the element that lists
every component instance and signal.
