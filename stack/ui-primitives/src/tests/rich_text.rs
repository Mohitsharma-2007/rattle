//! The rich text editor: its edits and its view here; links, pasted HTML,
//! undo and random edits each in a file of `rich_text/`.

mod html;
mod link;
mod random;
mod undo;

use super::{attr, nodes, role_attr, with_role};
use crate::rich_text::{
    Block, Document, Kind, Level, Link, List, Mark, Marks, Position, Refused, RichText, Run, Selection,
    MAX_CHARACTERS, MAX_PIECES,
};
use ui::a11y::{check, focus_order, Role};
use ui::render::render_to_string;

const BULLET: Kind = Kind::Item(List::Bulleted);
const NUMBER: Kind = Kind::Item(List::Numbered);

fn heading(level: u8) -> Kind {
    Kind::Heading(Level::new(level))
}

fn plain(kind: Kind, text: &str) -> Block {
    Block::new(kind, [Run::new(text, Marks::default())])
}

fn editor(blocks: Vec<Block>) -> RichText {
    RichText::new(Document::new(blocks).unwrap())
}

/// An editor of one paragraph, with the caret at its end.
fn paragraph(text: &str) -> RichText {
    let mut editor = editor(vec![plain(Kind::Paragraph, text)]);
    caret(&mut editor, 0, usize::MAX);
    editor
}

fn caret(editor: &mut RichText, block: usize, offset: usize) {
    editor.select(Selection::caret(Position::new(block, offset)));
}

fn select(editor: &mut RichText, from: (usize, usize), to: (usize, usize)) {
    editor.select(Selection::new(Position::new(from.0, from.1), Position::new(to.0, to.1)));
}

fn at(editor: &RichText) -> (usize, usize) {
    assert!(editor.selection().is_caret(), "{:?}", editor.selection());
    (editor.selection().focus.block, editor.selection().focus.offset)
}

/// The document in short: a line for each block, `*bold*`, `_italic_`,
/// `[text](address)`, and `/` for a line break inside a block.
fn short(document: &Document) -> String {
    let run = |run: &Run| {
        let mut text = run.text().replace('\n', "/");
        if run.marks().italic {
            text = format!("_{text}_");
        }
        if run.marks().bold {
            text = format!("*{text}*");
        }
        match &run.marks().link {
            Some(link) => format!("[{text}]({})", link.address()),
            None => text,
        }
    };
    let block = |block: &Block| {
        let sign = match block.kind() {
            Kind::Paragraph => String::new(),
            Kind::Heading(level) => "#".repeat(level.get().into()) + " ",
            Kind::Item(List::Bulleted) => "- ".to_string(),
            Kind::Item(List::Numbered) => "1. ".to_string(),
        };
        sign + &block.runs().iter().map(run).collect::<String>()
    };
    document.blocks().iter().map(block).collect::<Vec<_>>().join("\n")
}

fn shown(editor: &RichText) -> String {
    short(editor.document())
}

#[test]
fn a_new_editor_is_one_empty_paragraph_and_a_document_is_never_without_a_block() {
    let mut new = RichText::default();
    assert_eq!(new.document().blocks(), [plain(Kind::Paragraph, "")]);
    assert_eq!(Document::new(Vec::new()), Ok(Document::default()));
    new.backspace();
    new.delete();
    new.undo();
    new.redo();
    assert_eq!((new.document(), at(&new)), (&Document::default(), (0, 0)));
}

#[test]
fn text_with_the_same_marks_is_one_run_and_empty_runs_are_none() {
    let bold = Marks { bold: true, ..Marks::default() };
    let runs = [("a", false), ("b", false), ("", true), ("c", false), ("d", true), ("", false), ("e", true)];
    let runs = runs.map(|(text, is_bold)| Run::new(text, if is_bold { bold.clone() } else { Marks::default() }));
    let block = Block::new(Kind::Paragraph, runs);
    assert_eq!(block.runs(), [Run::new("abc", Marks::default()), Run::new("de", bold)]);
    assert_eq!(block.len(), 5);

    // Deleting what stood between them joins the runs beside it.
    let mut editor = editor(vec![block]);
    select(&mut editor, (0, 1), (0, 2));
    editor.toggle(Mark::Italic).unwrap();
    assert_eq!(shown(&editor), "a_b_c*de*");
    editor.backspace();
    assert_eq!(editor.document().blocks()[0].runs().len(), 2);
    assert_eq!(shown(&editor), "ac*de*");
}

#[test]
fn text_holds_no_control_characters_and_every_line_break_is_one_kind() {
    let mut editor = paragraph("");
    editor.insert_text("a\0b\u{1b}[31m\tc\r\nd\re\u{2028}f\u{7f}\u{9b}g").unwrap();
    assert_eq!(editor.document().blocks()[0].runs()[0].text(), "ab[31m\tc\nd\ne\nfg");
    // What turns the direction of text or joins letters is text.
    editor.insert_text("\u{200f}\u{202b}א\u{202c}\u{200d}").unwrap();
    assert!(editor.document().blocks()[0].runs()[0].text().ends_with("\u{200f}\u{202b}א\u{202c}\u{200d}"));
}

#[test]
fn a_heading_has_a_level_from_1_to_6() {
    assert_eq!([0, 1, 6, 9].map(|level| Level::new(level).get()), [1, 1, 6, 6]);
}

#[test]
fn a_selection_outside_the_text_is_the_nearest_inside() {
    let mut editor = editor(vec![plain(Kind::Paragraph, "é🦊"), plain(BULLET, "abc")]);
    select(&mut editor, (0, 9), (7, 1));
    assert_eq!(editor.selection(), Selection::new(Position::new(0, 2), Position::new(1, 3)));
    // Backwards is a selection too, and an edit leaves no place behind.
    select(&mut editor, (1, 2), (0, 1));
    editor.backspace();
    assert_eq!((shown(&editor), at(&editor)), ("éc".to_string(), (0, 1)));
}

#[test]
fn typed_text_takes_the_marks_before_the_caret() {
    let mut editor = editor(Vec::new());
    editor.paste_html("a<b>b</b>").unwrap();
    editor.insert_text("c").unwrap();
    caret(&mut editor, 0, 1);
    editor.insert_text("d").unwrap();
    assert_eq!(shown(&editor), "ad*bc*");
    // At the start of a block there is only what comes after.
    editor.delete_range(Position::new(0, 0), Position::new(0, 2));
    editor.insert_text("e").unwrap();
    assert_eq!(shown(&editor), "*ebc*");
    // Over other text, those of its start, as `is_on` shows them.
    let mut over = paragraph("");
    over.paste_html("a<b>b</b><i>c</i>").unwrap();
    select(&mut over, (0, 1), (0, 3));
    over.insert_text("x").unwrap();
    assert_eq!(shown(&over), "a*x*");
    select(&mut over, (0, 1), (0, 2));
    over.compose_start();
    over.compose_end("y").unwrap();
    assert_eq!(shown(&over), "a*y*");
}

#[test]
fn a_mark_is_on_when_all_of_the_selection_has_it() {
    let mut editor = editor(vec![plain(heading(1), "one"), plain(Kind::Paragraph, ""), plain(BULLET, "two")]);
    select(&mut editor, (0, 1), (2, 2));
    assert!(!editor.is_on(Mark::Bold));
    editor.toggle(Mark::Bold).unwrap();
    assert_eq!(shown(&editor), "# o*ne*\n\n- *tw*o");
    assert!(editor.is_on(Mark::Bold) && !editor.is_on(Mark::Italic));
    assert_eq!(editor.selection(), Selection::new(Position::new(0, 1), Position::new(2, 2)), "it stays selected");

    // Partly bold becomes bold first, then nothing is.
    select(&mut editor, (0, 0), (0, 3));
    editor.toggle(Mark::Bold).unwrap();
    assert_eq!(shown(&editor), "# *one*\n\n- *tw*o");
    editor.toggle(Mark::Bold).unwrap();
    assert_eq!(shown(&editor), "# one\n\n- *tw*o");
}

#[test]
fn a_mark_chosen_with_nothing_selected_is_for_what_is_typed_next() {
    let mut editor = paragraph("a");
    editor.toggle(Mark::Bold).unwrap();
    assert!(editor.is_on(Mark::Bold));
    editor.insert_text("b").unwrap();
    editor.toggle(Mark::Bold).unwrap();
    editor.insert_text("c").unwrap();
    assert_eq!(shown(&editor), "a*b*c");
    // Moving away forgets it; where the caret is already, it is no move.
    editor.toggle(Mark::Italic).unwrap();
    caret(&mut editor, 0, 3);
    assert!(editor.is_on(Mark::Italic));
    caret(&mut editor, 0, 0);
    caret(&mut editor, 0, 3);
    assert!(!editor.is_on(Mark::Italic));
    // Enter goes on in bold.
    editor.toggle(Mark::Bold).unwrap();
    editor.split().unwrap();
    editor.insert_text("d").unwrap();
    assert_eq!(shown(&editor), "a*b*c\n*d*");
}

#[test]
fn enter_ends_a_block_and_an_empty_item_leaves_the_list() {
    let mut editor = editor(vec![plain(heading(2), "title"), plain(NUMBER, "one")]);
    caret(&mut editor, 0, 2);
    editor.split().unwrap();
    assert_eq!((shown(&editor), at(&editor)), ("## ti\n## tle\n1. one".to_string(), (1, 0)));
    caret(&mut editor, 1, 3);
    editor.split().unwrap();
    assert_eq!(editor.kind(), Kind::Paragraph, "after a heading");
    caret(&mut editor, 3, 3);
    editor.split().unwrap();
    assert_eq!((shown(&editor), at(&editor)), ("## ti\n## tle\n\n1. one\n1. ".to_string(), (4, 0)));
    editor.split().unwrap();
    assert_eq!((shown(&editor), at(&editor)), ("## ti\n## tle\n\n1. one\n".to_string(), (4, 0)));
    // Over a selection, it goes first.
    select(&mut editor, (0, 1), (3, 2));
    editor.split().unwrap();
    assert_eq!((shown(&editor), at(&editor)), ("## t\n## e\n".to_string(), (1, 0)));
}

#[test]
fn backspace_at_the_start_makes_a_paragraph_and_then_joins() {
    let mut editor = editor(vec![plain(BULLET, "a"), plain(heading(1), "b"), plain(Kind::Paragraph, "")]);
    caret(&mut editor, 1, 0);
    editor.backspace();
    assert_eq!(shown(&editor), "- a\nb\n");
    editor.backspace();
    assert_eq!((shown(&editor), at(&editor)), ("- ab\n".to_string(), (0, 1)));
    // Delete at the end of a block is the same from the other side.
    editor.set_kind(heading(3));
    caret(&mut editor, 1, 0);
    editor.insert_text("c").unwrap();
    caret(&mut editor, 0, 2);
    editor.delete();
    assert_eq!((shown(&editor), at(&editor)), ("### abc".to_string(), (0, 2)));
    caret(&mut editor, 0, 0);
    editor.backspace();
    editor.backspace();
    assert_eq!(shown(&editor), "abc", "there is no block before it");
}

#[test]
fn an_empty_block_goes_and_the_one_it_joins_keeps_its_kind() {
    let mut editor = editor(vec![plain(Kind::Paragraph, ""), plain(heading(1), "b")]);
    editor.delete();
    assert_eq!(shown(&editor), "# b");
}

#[test]
fn backspace_and_delete_take_a_character_as_its_user_sees_it() {
    // A letter with two marks, a family, a hand with a skin tone, a flag, a
    // key with a ring, a letter for a tagged flag, Hangul in parts.
    for one in [
        "e\u{301}\u{323}", "👩\u{200d}👩\u{200d}👧", "👍🏽", "🇳🇱", "1\u{fe0f}\u{20e3}", "🏴\u{e0067}\u{e0062}\u{e007f}",
        "\u{1112}\u{1161}\u{11ab}", "é", "\n",
    ] {
        let mut editor = paragraph(&format!("a{one}"));
        editor.backspace();
        assert_eq!(shown(&editor), "a", "{one:?} before the caret");
        let mut editor = paragraph(&format!("{one}a"));
        caret(&mut editor, 0, 0);
        editor.delete();
        assert_eq!(shown(&editor), "a", "{one:?} after the caret");
    }
    // Two flags are four letters: one flag goes, or the odd letter.
    for (text, left) in [("🇳🇱🇩🇪", "🇳🇱"), ("🇳🇱🇩", "🇳🇱"), ("a👩👧", "a👩"), ("a \u{301}", "a ")] {
        let mut editor = paragraph(text);
        editor.backspace();
        assert_eq!(shown(&editor), left, "{text:?}");
    }
    let mut editor = paragraph("🇳🇱🇩🇪");
    caret(&mut editor, 0, 0);
    editor.delete();
    assert_eq!(shown(&editor), "🇩🇪");
}

#[test]
fn a_kind_is_for_every_block_the_selection_touches() {
    let mut editor = editor(["a", "b", "c", "d"].map(|text| plain(Kind::Paragraph, text)).to_vec());
    select(&mut editor, (2, 0), (1, 1));
    editor.set_kind(NUMBER);
    assert_eq!((shown(&editor), editor.kind()), ("a\n1. b\n1. c\nd".to_string(), NUMBER));
    editor.undo();
    assert_eq!(shown(&editor), "a\nb\nc\nd");
}

#[test]
fn pasted_lines_are_blocks_and_one_line_stays_in_its_block() {
    let mut editor = editor(vec![plain(BULLET, "ad")]);
    caret(&mut editor, 0, 1);
    editor.paste_text("b").unwrap();
    assert_eq!((shown(&editor), at(&editor)), ("- abd".to_string(), (0, 2)));
    editor.paste_text("1\r\n\r\n2\n").unwrap();
    assert_eq!((shown(&editor), at(&editor)), ("- ab1\n- \n- 2d".to_string(), (2, 1)));
    editor.paste_text("").unwrap();
    assert_eq!(shown(&editor), "- ab1\n- \n- 2d");
}

#[test]
fn pasted_blocks_go_on_in_the_block_that_is_there() {
    let blocks = "<h1>x</h1><ul><li>y</li></ul><p>z</p>";
    let mut into_text = paragraph("ab");
    caret(&mut into_text, 0, 1);
    into_text.paste_html(blocks).unwrap();
    assert_eq!((shown(&into_text), at(&into_text)), ("ax\n- y\nzb".to_string(), (2, 1)));
    // An empty block, or one that is all selected, takes the kind.
    for text in ["", "ab"] {
        let mut whole = paragraph(text);
        select(&mut whole, (0, 0), (0, 2));
        whole.paste_html(blocks).unwrap();
        assert_eq!(shown(&whole), "# x\n- y\nz");
    }
    // A paragraph has nothing to say about where it goes.
    let mut item = editor(vec![plain(BULLET, "")]);
    item.paste_html("<p>x</p>").unwrap();
    assert_eq!(shown(&item), "- x");
    // Nothing to paste deletes nothing.
    select(&mut item, (0, 0), (0, 1));
    item.paste_html("<script>x</script>").unwrap();
    assert_eq!((shown(&item), item.can_undo()), ("- x".to_string(), true));
    assert!(!item.selection().is_caret());
}

#[test]
fn a_document_that_is_full_refuses_more_and_stays_as_it_is() {
    // In characters, however many bytes they are.
    let mut full = paragraph(&"é".repeat(MAX_CHARACTERS));
    let before = full.clone();
    assert_eq!(full.insert_text("x"), Err(Refused::DocumentFull));
    assert_eq!(full.paste_text("x"), Err(Refused::DocumentFull));
    assert_eq!(full.paste_html("<p>x"), Err(Refused::DocumentFull));
    assert_eq!(full.paste_text(&"\r\n".repeat(2 * MAX_CHARACTERS)), Err(Refused::DocumentFull));
    full.compose_start();
    assert_eq!(full.compose("x"), Err(Refused::DocumentFull));
    full.compose_cancel();
    assert_eq!(full, before);
    full.backspace();
    full.insert_text("x").unwrap();
    assert_eq!(full.insert_text("x"), Err(Refused::DocumentFull));
    let blocks = vec![plain(Kind::Paragraph, &"x".repeat(MAX_CHARACTERS)), plain(Kind::Paragraph, "x")];
    assert_eq!(Document::new(blocks), Err(Refused::DocumentFull));

    // In blocks and runs.
    let mut full = editor(vec![plain(Kind::Paragraph, ""); MAX_PIECES]);
    let before = full.clone();
    assert_eq!(full.split(), Err(Refused::DocumentFull));
    assert_eq!(full.insert_text("x"), Err(Refused::DocumentFull));
    assert_eq!(full, before);
    assert_eq!(Document::new(vec![plain(Kind::Paragraph, ""); MAX_PIECES + 1]), Err(Refused::DocumentFull));

    // In line breaks, on every way in.
    let mut full = paragraph("");
    full.insert_text(&"\n".repeat(MAX_PIECES - 2)).unwrap();
    full.end_step();
    let before = full.clone();
    assert_eq!(full.insert_text("\n"), Err(Refused::DocumentFull));
    assert_eq!(full.paste_text("a\nb"), Err(Refused::DocumentFull));
    full.compose_start();
    assert_eq!(full.compose_end("\n"), Err(Refused::DocumentFull));
    assert_eq!(full, before);
    full.backspace();
    full.insert_text("\n").unwrap();
    assert_eq!(full.document(), before.document());
    let lines = |count| Document::new(vec![plain(Kind::Paragraph, &"\n".repeat(count))]);
    assert_eq!(lines(MAX_PIECES - 2).as_ref(), Ok(full.document()));
    assert_eq!(lines(MAX_PIECES - 1), Err(Refused::DocumentFull));

    // The address of a link counts for each run that has it.
    let link = Link::new(&format!("https://a.example/{}", "x".repeat(2_000)));
    let mut linked = editor(vec![plain(Kind::Paragraph, "x"); 600]);
    select(&mut linked, (0, 0), (599, 1));
    let before = linked.clone();
    assert_eq!(linked.set_link(link.clone()), Err(Refused::DocumentFull));
    assert_eq!(linked, before);
    select(&mut linked, (0, 0), (299, 1));
    linked.set_link(link).unwrap();
}

#[test]
fn the_view_has_the_roles_of_its_parts() {
    let mut editor = editor(vec![
        plain(heading(2), "Plan"),
        plain(BULLET, "one"),
        plain(BULLET, "two"),
        plain(NUMBER, "first"),
        plain(Kind::Paragraph, "See"),
    ]);
    caret(&mut editor, 4, 3);
    editor.paste_html(" <a href='https://a.example/'>the <b>pa<i>ge</i></b></a>").unwrap();
    let view = editor.view("Notes").unwrap();
    assert_eq!(check(&view), []);
    assert_eq!(role_attr(&view, Role::TextBox, "aria-label").as_deref(), Some("Notes"));
    assert_eq!(role_attr(&view, Role::TextBox, "aria-multiline").as_deref(), Some("true"));
    assert_eq!(role_attr(&view, Role::TextBox, "data-part").as_deref(), Some("editor"));
    // Tab stops at the text. A browser may not edit it by itself.
    assert_eq!(focus_order(&view)[0], Vec::<usize>::new());
    assert_eq!(role_attr(&view, Role::TextBox, "contenteditable"), None);
    assert_eq!(with_role(&view, Role::Heading(2)).len(), 1);
    // Items side by side are one list, and another kind of list is another.
    let lists = with_role(&view, Role::List);
    assert_eq!(lists.iter().map(|list| list.children.len()).collect::<Vec<_>>(), [2, 1]);
    // A link is one link, however many runs it has.
    let links = with_role(&view, Role::Link);
    assert_eq!(links.iter().map(|link| link.name.as_str()).collect::<Vec<_>>(), ["the pa ge"]);
    assert_eq!(attr(&view, &links[0].path, "href").as_deref(), Some("https://a.example/"));
    assert!(nodes(&view).iter().all(|node| node.role == Role::Text || attr(&view, &node.path, "data-part").is_some()));
}

#[test]
fn an_empty_line_at_the_end_of_a_block_holds_a_break() {
    let part = |tag: &str, part: &str, inside: &str| format!("<{tag} data-part=\"{part}\">{inside}</{tag}>");
    let br = "<br data-part=\"break\">";
    for (text, inside) in [("", br.to_string()), ("a\nb", format!("a{br}b")), ("a\n", format!("a{br}{br}"))] {
        let view = render_to_string(&paragraph(text).view("x").unwrap());
        assert!(view.contains(&part("p", "paragraph", &inside)), "{text:?} is {view}");
    }
}

#[test]
fn the_example_of_the_readme_is_true() {
    let mut editor = RichText::default();
    editor.paste_html("<h1 onclick='x()'>Plan</h1><p>See <a href='javascript:x()'>this</a><script>x()</script>").unwrap();
    editor.toggle(Mark::Bold).unwrap();
    editor.insert_text(" now").unwrap();
    assert_eq!(shown(&editor), "# Plan\nSee this* now*");
    editor.undo();
    assert_eq!(shown(&editor), "# Plan\nSee this");
}
