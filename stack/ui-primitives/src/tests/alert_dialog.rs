use super::{attr, node, text, with_role};
use crate::alert_dialog::{AlertDialog, Answer, Answered};
use crate::Key;
use ui::a11y::{focus_order, Role};
use ui::diff::Path;
use ui::element::Element;

const CANCEL: [usize; 2] = [1, 2];
const CONFIRM: [usize; 2] = [1, 3];

fn delete() -> AlertDialog {
    AlertDialog::new("delete", "Delete", Some("Keep"))
}

/// A page: the button that opens the dialog at [0], the dialog at [1].
fn page(dialog: &AlertDialog) -> Element {
    let view = dialog.view("Delete the file?", "It can't be brought back.").unwrap();
    node("div", &[], vec![node("button", &[], vec![text("Delete")]), view])
}

fn alert_role() -> Role {
    Role::Other("alertdialog".to_string())
}

#[test]
fn only_an_answer_closes_it() {
    let (at, opener): (Path, Path) = (vec![1], vec![0]);
    let mut dialog = delete();
    assert_eq!(dialog.answer(Answer::Confirm), Answered::default(), "closed: nothing to answer");
    assert_eq!(dialog.click_outside(&at), Answered::default(), "closed: nothing to go back to");
    dialog.open(&at, opener.clone());
    let outside = dialog.click_outside(&at);
    assert_eq!(outside, Answered { focus: Some(CANCEL.to_vec()), answer: None }, "focus comes back, no answer");
    assert!(dialog.is_open(), "a click outside does not close it");
    for key in [Key::Enter, Key::Space, Key::Down, Key::Char('d')] {
        assert_eq!(dialog.key(&at, Some(&CONFIRM.to_vec()), key), Answered::default(), "{key:?} is the button's");
    }
    assert!(dialog.is_open());
    let answered = dialog.answer(Answer::Confirm);
    assert_eq!(answered, Answered { focus: Some(opener.clone()), answer: Some(Answer::Confirm) });
    assert!(!dialog.is_open());
    assert_eq!(dialog.answer(Answer::Confirm), Answered::default(), "answered once");
    dialog.open(&at, opener.clone());
    let escaped = dialog.key(&at, Some(&CONFIRM.to_vec()), Key::Escape);
    assert_eq!(escaped, Answered { focus: Some(opener), answer: Some(Answer::Cancel) }, "Escape is the cancel button");
    assert!(!dialog.is_open());
}

#[test]
fn focus_starts_on_cancel_and_stays_on_the_buttons() {
    let at: Path = vec![1];
    let mut dialog = delete();
    assert_eq!(dialog.key(&at, None, Key::Tab), Answered::default(), "closed, it traps nothing");
    let first = dialog.open(&at, vec![0]);
    let stops: Vec<Path> = focus_order(&page(&dialog)).into_iter().filter(|path| path.starts_with(&at)).collect();
    assert_eq!(stops, [CANCEL.to_vec(), CONFIRM.to_vec()], "the paths it uses are the buttons of the view");
    assert_eq!(super::at(&page(&dialog), &first).children(), [text("Keep")], "the answer that changes nothing");
    let mut tab = |from: &[usize], key| dialog.key(&at, Some(&from.to_vec()), key).focus.unwrap();
    assert_eq!(tab(&CANCEL, Key::Tab), CONFIRM);
    assert_eq!(tab(&CONFIRM, Key::Tab), CANCEL, "round to the first");
    assert_eq!(tab(&CANCEL, Key::BackTab), CONFIRM, "round to the last");
    assert_eq!(tab(&[0], Key::Tab), CANCEL, "focus outside is pulled in");
}

#[test]
fn a_notice_without_cancel_waits_for_its_one_button() {
    let at: Path = vec![1];
    let mut notice = AlertDialog::new("moved", "OK", None);
    assert_eq!(notice.open(&at, vec![0]), CANCEL, "the only button, in the first place");
    assert_eq!(super::at(&page(&notice), &CANCEL.to_vec()).children(), [text("OK")]);
    assert_eq!(notice.key(&at, Some(&CANCEL.to_vec()), Key::Tab).focus, Some(CANCEL.to_vec()), "Tab stays on it");
    assert_eq!(notice.key(&at, Some(&CANCEL.to_vec()), Key::Escape), Answered::default());
    assert_eq!(notice.answer(Answer::Cancel), Answered::default(), "there is no such button");
    assert!(notice.is_open(), "Escape is no answer when nothing can be cancelled");
    assert_eq!(notice.answer(Answer::Confirm).answer, Some(Answer::Confirm));
    assert!(!notice.is_open());
}

#[test]
fn an_open_one_is_a_modal_alert_with_its_message() {
    let mut dialog = delete();
    let closed = page(&dialog);
    assert!(with_role(&closed, alert_role()).is_empty(), "closed, it is out of the tree");
    assert_eq!(focus_order(&closed), [vec![0]], "closed, Tab reaches only the opener");
    dialog.open(&vec![1], vec![0]);
    let open = page(&dialog);
    let found = with_role(&open, alert_role());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "Delete the file?", "named by its title");
    assert_eq!(attr(&open, &found[0].path, "aria-modal").as_deref(), Some("true"));
    let described = attr(&open, &found[0].path, "aria-describedby");
    let message = with_role(&open, Role::Paragraph).remove(0);
    assert_eq!(attr(&open, &message.path, "id"), described, "described by its message");
    assert_eq!(super::at(&open, &message.path).children(), [text("It can't be brought back.")]);
    let buttons = with_role(&found_only(&open), Role::Button);
    let names: Vec<&str> = buttons.iter().map(|button| button.name.as_str()).collect();
    assert_eq!(names, ["Keep", "Delete"]);
}

/// The dialog of the page alone.
fn found_only(page: &Element) -> Element {
    Element::node(super::at(page, &vec![1]).clone())
}
