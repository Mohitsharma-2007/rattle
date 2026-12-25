//! What one step of undo is, and how much is kept.

use super::*;
use crate::rich_text::{MAX_ADDRESS, MAX_BYTES, MAX_HTML, MAX_STEPS};

/// Types `text` as a keyboard does: a character at a time, and after each
/// the platform says where the caret is.
fn type_keys(editor: &mut RichText, text: &str) {
    for c in text.chars() {
        editor.insert_text(c.encode_utf8(&mut [0; 4])).unwrap();
        editor.select(editor.selection());
    }
}

/// What is shown after each undo, until there is none.
fn undone(editor: &mut RichText) -> Vec<String> {
    let mut shown_after = Vec::new();
    while editor.can_undo() {
        editor.undo();
        shown_after.push(shown(editor));
    }
    shown_after
}

#[test]
fn a_typed_word_with_its_spaces_is_one_step() {
    let mut editor = paragraph("");
    type_keys(&mut editor, "one  two, three");
    let end = editor.clone();
    assert_eq!(undone(&mut editor), ["one  two, ", "one  ", ""]);
    assert_eq!(at(&editor), (0, 0));
    for shown_after in ["one  ", "one  two, ", "one  two, three"] {
        editor.redo();
        assert_eq!((shown(&editor).as_str(), at(&editor)), (shown_after, (0, shown_after.len())));
    }
    assert!(!editor.can_redo());
    assert_eq!((editor.document(), editor.selection()), (end.document(), end.selection()));
}

#[test]
fn writing_without_spaces_is_cut_into_steps() {
    let mut editor = paragraph("");
    type_keys(&mut editor, &"字".repeat(100));
    let lengths: Vec<usize> = undone(&mut editor).iter().map(|shown| shown.chars().count()).collect();
    assert_eq!(lengths, [80, 40, 0]);
}

#[test]
fn a_move_a_pause_a_mark_or_another_edit_ends_the_step() {
    let ends: [(&str, fn(&mut RichText)); 4] = [
        ("a move", |editor| {
            caret(editor, 0, 0);
            caret(editor, 0, usize::MAX);
        }),
        ("a pause", RichText::end_step),
        ("a mark", |editor| {
            editor.toggle(Mark::Bold).unwrap();
            editor.toggle(Mark::Bold).unwrap();
        }),
        ("undo", |editor| {
            editor.undo();
            editor.redo();
        }),
    ];
    for (name, end) in ends {
        let mut editor = paragraph("");
        type_keys(&mut editor, "ab");
        end(&mut editor);
        type_keys(&mut editor, "cd");
        assert_eq!(undone(&mut editor), ["ab", ""], "{name}");
    }
    let mut editor = paragraph("");
    type_keys(&mut editor, "abc");
    editor.backspace();
    type_keys(&mut editor, "d");
    editor.split().unwrap();
    type_keys(&mut editor, "e");
    assert_eq!(undone(&mut editor), ["abd\n", "abd", "ab", "abc", ""]);
}

#[test]
fn letters_deleted_in_a_row_are_one_step_either_way() {
    let mut editor = paragraph("one two");
    (0..5).for_each(|_| editor.backspace());
    assert_eq!(shown(&editor), "on");
    assert_eq!(undone(&mut editor), ["one", "one two"]);
    assert_eq!(at(&editor), (0, 7));
    editor.redo();
    editor.redo();
    assert_eq!((shown(&editor), at(&editor)), ("on".to_string(), (0, 2)));

    let mut editor = paragraph("one two");
    caret(&mut editor, 0, 0);
    (0..5).for_each(|_| editor.delete());
    assert_eq!(shown(&editor), "wo");
    assert_eq!(undone(&mut editor), ["two", "one two"]);
    // One way and then the other are two.
    let mut editor = paragraph("abcd");
    caret(&mut editor, 0, 2);
    editor.backspace();
    editor.delete();
    assert_eq!(undone(&mut editor), ["acd", "abcd"]);
}

#[test]
fn typing_over_a_selection_gives_it_back_in_one_step() {
    let mut editor = editor(vec![plain(BULLET, "one"), plain(heading(1), "two")]);
    let start = editor.document().clone();
    select(&mut editor, (1, 1), (0, 1));
    let selection = editor.selection();
    type_keys(&mut editor, "xy");
    assert_eq!(shown(&editor), "- oxywo");
    editor.undo();
    assert_eq!((editor.document(), editor.selection()), (&start, selection));
    // A new edit forgets what was undone.
    editor.redo();
    editor.undo();
    editor.set_kind(NUMBER);
    assert!(!editor.can_redo());
    editor.redo();
    assert_eq!(shown(&editor), "1. one\n1. two");
}

#[test]
fn an_edit_that_changes_nothing_is_no_step() {
    let mut editor = paragraph("ab");
    select(&mut editor, (0, 0), (0, 2));
    editor.set_link(None).unwrap();
    editor.set_kind(Kind::Paragraph);
    editor.insert_text("").unwrap();
    editor.insert_text("ab").unwrap();
    editor.delete_range(Position::new(0, 1), Position::new(0, 1));
    editor.paste_text("\n").unwrap();
    assert_eq!((shown(&editor), at(&editor), editor.can_undo()), ("ab".to_string(), (0, 2), false));
}

#[test]
fn a_composition_is_one_step() {
    let mut editor = paragraph("");
    type_keys(&mut editor, "a");
    editor.compose_start();
    for draft in ["に", "にh", "にほ", "にほn", "にほん", "日本"] {
        editor.compose(draft).unwrap();
        assert_eq!((shown(&editor), at(&editor).1), (format!("a{draft}"), 1 + draft.chars().count()));
        // Where the platform says the caret is counts for nothing until the end.
        caret(&mut editor, 0, 1);
        assert_eq!(at(&editor).1, 1 + draft.chars().count());
    }
    editor.compose_end("日本").unwrap();
    type_keys(&mut editor, "b");
    assert_eq!(shown(&editor), "a日本b");
    assert_eq!(undone(&mut editor), ["a日本", "a", ""]);
}

#[test]
fn a_composition_over_a_selection_gives_it_back_when_cancelled() {
    let cancels: [fn(&mut RichText); 3] = [
        RichText::compose_cancel,
        |editor| editor.compose_end("").unwrap(),
        |editor| editor.compose_end("\0").unwrap(),
    ];
    for cancel in cancels {
        let mut editor = editor(vec![plain(BULLET, "one"), plain(heading(1), "two")]);
        editor.set_kind(NUMBER);
        select(&mut editor, (0, 1), (1, 1));
        let before = editor.clone();
        editor.compose_start();
        editor.compose("x").unwrap();
        editor.compose("").unwrap();
        assert_eq!(shown(&editor), "1. owo");
        cancel(&mut editor);
        assert_eq!((editor.document(), editor.selection()), (before.document(), before.selection()));
        editor.undo();
        assert_eq!(shown(&editor), "- one\n# two", "there was no step");
    }
    // One that ends with the text it replaced is none either.
    let mut same = paragraph("ab");
    select(&mut same, (0, 0), (0, 2));
    same.compose_start();
    same.compose("x").unwrap();
    same.compose_end("ab").unwrap();
    assert_eq!((shown(&same), same.can_undo()), ("ab".to_string(), false));
}

#[test]
fn another_edit_makes_the_draft_final_and_the_rest_of_the_composition_is_ignored() {
    let edits: [(fn(&mut RichText), &str); 4] = [
        (|editor| editor.split().unwrap(), "ax\n"),
        (|editor| editor.insert_text("b").unwrap(), "axb"),
        (RichText::backspace, "a"),
        (RichText::undo, "a"),
    ];
    for (edit, after) in edits {
        let mut editor = paragraph("a");
        editor.compose_start();
        editor.compose("x").unwrap();
        edit(&mut editor);
        assert_eq!(shown(&editor), after);
        editor.compose("xy").unwrap();
        editor.compose_end("xyz").unwrap();
        editor.compose_cancel();
        assert_eq!(shown(&editor), after);
    }
    // Undone in the middle, the draft comes back with redo.
    let mut editor = paragraph("a");
    editor.compose_start();
    editor.compose("x").unwrap();
    assert!(editor.can_undo());
    editor.undo();
    assert!(!editor.can_undo());
    editor.redo();
    assert_eq!(shown(&editor), "ax");
    // Text composed so far is a step to undo, and leaves none to redo.
    editor.undo();
    editor.compose_start();
    assert!(editor.can_redo() && !editor.can_undo());
    editor.compose("y").unwrap();
    assert!(editor.can_undo() && !editor.can_redo());
    editor.compose("").unwrap();
    assert!(editor.can_redo() && !editor.can_undo());
    editor.redo();
    assert_eq!(shown(&editor), "ax");
}

#[test]
fn a_composition_whose_end_is_refused_keeps_what_fitted() {
    let mut editor = paragraph(&"a".repeat(MAX_CHARACTERS - 1));
    let start = editor.document().clone();
    editor.compose_start();
    editor.compose("x").unwrap();
    let fitted = editor.document().clone();
    assert_eq!(editor.compose_end("xy"), Err(Refused::DocumentFull));
    assert_eq!(editor.document(), &fitted);
    editor.undo();
    assert_eq!((editor.document(), editor.can_undo()), (&start, false));
}

#[test]
fn a_composition_has_the_marks_of_typed_text() {
    let mut editor = paragraph("a");
    editor.toggle(Mark::Bold).unwrap();
    editor.compose_start();
    editor.compose("x").unwrap();
    editor.compose_cancel();
    assert!(editor.is_on(Mark::Bold), "it was cancelled, and bold is still chosen");
    editor.compose_start();
    editor.compose_end("x").unwrap();
    assert_eq!(shown(&editor), "a*x*");
    // Nor does one that never had a text take the choice away.
    editor.toggle(Mark::Italic).unwrap();
    editor.compose_start();
    editor.insert_text("y").unwrap();
    assert_eq!(shown(&editor), "a*x**_y_*");
}

#[test]
fn the_last_hundred_steps_are_kept() {
    let mut editor = paragraph("");
    for _ in 0..MAX_STEPS + 20 {
        editor.insert_text("x").unwrap();
        editor.end_step();
    }
    assert_eq!(editor.held().0, MAX_STEPS);
    assert_eq!(undone(&mut editor).last().map(String::as_str), Some("x".repeat(20).as_str()));
}

#[test]
fn typing_in_a_very_long_paragraph_keeps_every_step_and_holds_only_what_changed() {
    let long = "word ".repeat(MAX_CHARACTERS / 5 - 1_000);
    let mut editor = paragraph(&long);
    let start = editor.document().clone();
    caret(&mut editor, 0, 1_000);
    for _ in 0..MAX_STEPS {
        editor.insert_text("new ").unwrap();
    }
    editor.split().unwrap();
    editor.backspace();
    editor.undo();
    let (steps, bytes) = editor.held();
    // The paragraph is 995,000 bytes. A block without text counts 64.
    assert!(steps == MAX_STEPS && bytes < 200 * MAX_STEPS, "{steps} steps hold {bytes} bytes");
    while editor.can_undo() {
        editor.undo();
    }
    let kept = MAX_STEPS - 2;
    assert_eq!(editor.held().0, MAX_STEPS);
    assert_eq!(editor.document().blocks()[0].len(), start.blocks()[0].len() + 4 * (MAX_STEPS - kept));
}

#[test]
fn a_paste_of_nearly_the_limit_undone_and_redone_stays_within_what_is_kept() {
    let paragraphs = "é".repeat(990) + "\n";
    let mut editor = paragraph("");
    editor.paste_text(&paragraphs.repeat(1_000)).unwrap();
    let full = editor.document().clone();
    let sound = |editor: &RichText| {
        let (steps, bytes) = editor.held();
        assert!(steps <= MAX_STEPS && bytes <= MAX_BYTES, "{steps} steps hold {bytes} bytes");
    };
    for _ in 0..100 {
        editor.undo();
        sound(&editor);
        assert_eq!(shown(&editor), "");
        editor.redo();
        sound(&editor);
    }
    assert_eq!(editor.document(), &full);
    // One full document in place of another, again and again: the oldest
    // steps go, and the last one can always be undone.
    for turn in 0..5 {
        select(&mut editor, (0, 0), (usize::MAX, 0));
        let other = if turn % 2 == 0 { "🦊" } else { "é" };
        editor.paste_text(&(other.repeat(990) + "\n").repeat(1_000)).unwrap();
        sound(&editor);
        let after = editor.document().clone();
        assert!(editor.can_undo());
        editor.undo();
        editor.redo();
        assert_eq!(editor.document(), &after);
    }
    assert!(editor.held().0 < 5);
}

/// A paragraph of short runs, bold and not in turn.
fn many_runs() -> RichText {
    let mut editor = paragraph("");
    editor.paste_html(&"<b>x</b>y".repeat(1_000)).unwrap();
    RichText::new(editor.document().clone())
}

/// What is cut out of a long text must not keep the memory of all of it.
#[test]
fn a_step_holds_the_memory_of_what_changed_and_not_of_what_it_was_cut_from() {
    let long = || paragraph(&"a".repeat(100_000));
    let delete_first = |editor: &mut RichText| {
        caret(editor, 0, 0);
        editor.delete();
    };
    type Case = (&'static str, RichText, usize, fn(&mut RichText));
    let cases: [Case; 7] = [
        ("backspace, in the longest paragraph", paragraph(&"a".repeat(MAX_CHARACTERS)), MAX_STEPS, |editor| {
            caret(editor, 0, 1);
            editor.backspace();
        }),
        ("delete", long(), 20, delete_first),
        ("typing over a selection", long(), 20, |editor| {
            select(editor, (0, 0), (0, 2));
            editor.insert_text("b").unwrap();
        }),
        ("bold", long(), 20, |editor| {
            select(editor, (0, 0), (0, 1));
            editor.toggle(Mark::Bold).unwrap();
        }),
        ("an input method over a selection", long(), 20, |editor| {
            select(editor, (0, 0), (0, 2));
            editor.compose_start();
            editor.compose("bc").unwrap();
            editor.compose_end("b").unwrap();
        }),
        ("delete, in many runs", many_runs(), 20, delete_first),
        ("a selection over two blocks", many_runs(), 30, |editor| {
            // Each turn is three steps: a cut in two, a letter, and both gone.
            caret(editor, 0, 1);
            editor.split().unwrap();
            editor.insert_text("z").unwrap();
            select(editor, (0, 1), (1, 1));
            editor.backspace();
        }),
    ];
    for (name, mut editor, steps, edit) in cases {
        let small = |editor: &RichText| {
            let (steps, bytes) = editor.held();
            assert!(bytes < 200 * steps, "{name}: {steps} steps hold {bytes} bytes");
        };
        while editor.held().0 < steps {
            edit(&mut editor);
            editor.end_step();
            small(&editor);
        }
        let after = editor.document().clone();
        while editor.can_undo() {
            editor.undo();
            small(&editor);
        }
        while editor.can_redo() {
            editor.redo();
            small(&editor);
        }
        assert_eq!(editor.document(), &after, "{name}");
    }
}

#[test]
fn the_document_holds_no_memory_of_what_was_cut_off() {
    // A text as long as the paragraph would stay in each of the blocks.
    let mut editor = paragraph(&"a".repeat(100_000));
    for block in 0..50 {
        caret(&mut editor, block, 1);
        editor.split().unwrap();
    }
    let held = editor.document().held();
    assert!(held < 300_000, "100,000 letters take {held} bytes");
    // The same with room for the runs of the paragraph.
    let mut editor = many_runs();
    let before = editor.document().held();
    for block in 0..50 {
        caret(&mut editor, block, 0);
        editor.split().unwrap();
    }
    let held = editor.document().held();
    assert!(held < 2 * before, "2,000 runs took {before} bytes and take {held}");
}

#[test]
fn a_paste_that_is_refused_by_itself_leaves_the_composition_open() {
    let pastes: [fn(&mut RichText) -> Result<(), Refused>; 7] = [
        |editor| editor.paste_html(&" ".repeat(MAX_HTML + 1)),
        |editor| editor.paste_html(&"x".repeat(2 * MAX_CHARACTERS)),
        |editor| editor.paste_text(&"x".repeat(2 * MAX_CHARACTERS)),
        // One too much.
        |editor| editor.paste_html(&"x".repeat(MAX_CHARACTERS + 1)),
        |editor| editor.paste_text(&"x".repeat(MAX_CHARACTERS + 1)),
        |editor| editor.paste_html(&("<p>x".repeat(MAX_PIECES / 2) + "<b>x")),
        |editor| editor.paste_text(&("x\n".repeat(MAX_PIECES / 2) + "\n")),
    ];
    for paste in pastes {
        let mut editor = paragraph("a");
        editor.insert_text("b").unwrap();
        editor.undo();
        editor.compose_start();
        editor.compose("x").unwrap();
        let before = editor.clone();
        assert!(paste(&mut editor).is_err());
        assert_eq!(editor, before);
        editor.compose_cancel();
        editor.redo();
        assert_eq!(shown(&editor), "ab");
    }
}

#[test]
fn a_plain_paste_counts_each_inherited_link_before_ending_the_composition() {
    let prefix = "https://example.org/";
    let link = Link::new(&format!("{prefix}{}", "x".repeat(MAX_ADDRESS - prefix.len()))).unwrap();
    let marks = Marks { link: Some(link.clone()), ..Marks::default() };
    let mut editor = editor(vec![Block::new(Kind::Paragraph, [Run::new("ab", marks)])]);
    caret(&mut editor, 0, 1);
    let original = editor.document().clone();
    editor.compose_start();
    editor.compose("c").unwrap();
    let composed = editor.clone();

    assert_eq!(editor.paste_text(&"x\n".repeat(489)), Err(Refused::DocumentFull));
    assert!(editor == composed, "the refused paste leaves the composition and history intact");
    editor.compose_cancel();
    assert_eq!(editor.document(), &original);

    let mut editor = composed;
    editor.paste_text(&"x\n".repeat(488)).unwrap();
    editor.compose_cancel();
    let blocks = editor.document().blocks();
    assert_eq!(blocks.len(), 488);
    assert!(blocks.iter().all(|block| {
        matches!(block.runs(), [run] if run.marks().link.as_ref() == Some(&link))
    }));
    assert_eq!(blocks[0].runs()[0].text(), "acx");
    assert_eq!(blocks[487].runs()[0].text(), "xb");
    editor.undo();
    editor.undo();
    assert_eq!(editor.document(), &original);
}

#[test]
fn a_paste_with_no_room_in_the_document_makes_the_composition_final() {
    let pastes: [fn(&mut RichText) -> Result<(), Refused>; 2] =
        [|editor| editor.paste_html("yy"), |editor| editor.paste_text("yy")];
    for paste in pastes {
        let mut editor = paragraph(&"a".repeat(MAX_CHARACTERS - 1));
        let start = editor.document().clone();
        editor.compose_start();
        editor.compose("x").unwrap();
        let composed = editor.document().clone();
        assert_eq!(paste(&mut editor), Err(Refused::DocumentFull));
        editor.compose_cancel();
        assert_eq!(editor.document(), &composed);
        editor.undo();
        assert_eq!((editor.document(), editor.can_undo()), (&start, false));
    }
}
