//! Random edits: the document is sound after each, undo of everything
//! gives the start again and redo the end.

use super::*;

/// A small deterministic generator, so a failure reproduces from its seed.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }
}

const TEXTS: [&str; 10] = ["a", "word ", " ", "é", "e\u{301}", "🇳🇱", "x\ny", "日本", "<b>&amp;", "\0"];
const PAGES: [&str; 7] = [
    "<b>bold",
    "<p>one<p><i>two</i>",
    "<ul><li>a<li>b <a href=https://a.example/>c</a></ul>",
    "<h1>x</h1>y<br>z<br>",
    "<script>x</script>",
    "a <a href=javascript:x>b</a> < c",
    "<ol><li><p><br></p>",
];

fn place(rng: &mut Rng, editor: &RichText) -> Position {
    // Sometimes outside.
    let block = rng.below(editor.document().blocks().len() + 1);
    Position::new(block, rng.below(8))
}

fn edit(rng: &mut Rng, editor: &mut RichText) {
    let link = Link::new("https://b.example/");
    match rng.below(24) {
        0..=3 => editor.insert_text(rng.pick(&TEXTS)).unwrap(),
        4 | 5 => {
            let at = place(rng, editor);
            editor.select(Selection::caret(at));
        }
        6 | 7 => {
            let selection = Selection::new(place(rng, editor), place(rng, editor));
            editor.select(selection);
        }
        8 => editor.split().unwrap(),
        9 | 10 => editor.backspace(),
        11 => editor.delete(),
        12 => {
            let (from, to) = (place(rng, editor), place(rng, editor));
            editor.delete_range(from, to);
        }
        13 => editor.set_kind(*rng.pick(&[Kind::Paragraph, heading(2), BULLET, NUMBER])),
        14 => editor.toggle(*rng.pick(&[Mark::Bold, Mark::Italic])).unwrap(),
        15 => editor.set_link(rng.pick(&[link, None]).clone()).unwrap(),
        16 => editor.paste_html(rng.pick(&PAGES)).unwrap(),
        17 => editor.paste_text(rng.pick(&["a\nb\n\nc", "d", "\n"])).unwrap(),
        18 => editor.compose_start(),
        19 | 20 => editor.compose(rng.pick(&["", "に", "にほん"])).unwrap(),
        21 => editor.compose_end(rng.pick(&["日本", ""])).unwrap(),
        22 => match rng.below(2) {
            0 => editor.compose_cancel(),
            _ => editor.end_step(),
        },
        _ => match rng.below(3) {
            0 => editor.redo(),
            _ => editor.undo(),
        },
    }
}

/// Everything that is always true.
fn assert_sound(editor: &RichText, when: &str) {
    let document = editor.document();
    assert!(!document.blocks().is_empty(), "{when}");
    for block in document.blocks() {
        let runs = block.runs();
        assert!(runs.windows(2).all(|two| two[0].marks() != two[1].marks()), "{when}: {runs:?}");
        for run in runs {
            assert!(!run.text().is_empty(), "{when}: {runs:?}");
            assert!(run.text().chars().all(|c| !c.is_control() || c == '\n' || c == '\t'), "{when}: {runs:?}");
        }
    }
    // Made anew from its blocks it is the same, the sizes that are kept too.
    assert_eq!(Document::new(document.blocks().to_vec()).as_ref(), Ok(document), "{when}");
    let selection = editor.selection();
    for at in [selection.anchor, selection.focus] {
        assert!(document.blocks().get(at.block).is_some_and(|block| at.offset <= block.len()), "{when}: {at:?}");
    }
    editor.held();
}

#[test]
fn random_edits_keep_the_document_sound_and_undo_gives_the_start_again() {
    for seed in 1..=300u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut editor = editor(vec![plain(heading(1), "one"), plain(BULLET, "two three"), plain(Kind::Paragraph, "")]);
        let start = editor.document().clone();
        // Fewer edits than steps are kept, so none is forgotten.
        for turn in 0..90 {
            edit(&mut rng, &mut editor);
            assert_sound(&editor, &format!("seed {seed}, edit {turn}"));
        }
        // An edit that is none makes a last draft final.
        editor.delete_range(Position::default(), Position::default());
        while editor.can_redo() {
            editor.redo();
        }
        let end = editor.document().clone();
        let mut steps = Vec::new();
        while editor.can_undo() {
            steps.push(editor.document().clone());
            editor.undo();
            assert_sound(&editor, &format!("seed {seed}, undo {}", steps.len()));
        }
        assert_eq!(editor.document(), &start, "seed {seed}");
        while let Some(after) = steps.pop() {
            editor.redo();
            assert_eq!(editor.document(), &after, "seed {seed}, redo {}", steps.len());
        }
        assert_eq!((editor.document(), editor.can_redo()), (&end, false), "seed {seed}");
    }
}

#[test]
fn a_page_read_back_is_the_same_document() {
    let read = |document: &Document| {
        let mut other = RichText::default();
        other.paste_html(&render_to_string(&RichText::new(document.clone()).view("x").unwrap())).unwrap();
        other.document().clone()
    };
    let mut editor = editor(Vec::new());
    let all = "<h3>a <b>b </b><i>c</i></h3><p><br><p><b><a href=mailto:a@b.example>d<i>e</i></a><br>f<br><br></b>\
        <ol><li>g<li><br></ol><ul><li>&lt;h&gt;</ul>";
    editor.paste_html(all).unwrap();
    let short = "### a *b *_c_\n\n[*d*](mailto:a@b.example)[*_e_*](mailto:a@b.example)*/f/*\n1. g\n1. \n- <h>";
    assert_eq!(shown(&editor), short);
    assert_eq!(&read(editor.document()), editor.document());

    for seed in 1..=200u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut editor = RichText::default();
        for _ in 0..30 {
            edit(&mut rng, &mut editor);
        }
        // HTML has no spaces at the ends of a line nor two in a row, so the
        // first reading may drop some, and the second has none to drop.
        let once = read(editor.document());
        assert_eq!(read(&once), once, "seed {seed}");
        // A block of nothing but spaces is none.
        let letters = |document: &Document| -> Vec<(Kind, String)> {
            let text = |block: &Block| block.runs().iter().map(Run::text).collect::<String>().replace(' ', "");
            let blocks = document.blocks().iter().map(|block| (block.kind(), text(block)));
            blocks.filter(|(_, text)| !text.is_empty()).collect()
        };
        assert_eq!(letters(&once), letters(editor.document()), "seed {seed}");
    }
}
