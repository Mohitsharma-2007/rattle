use super::{at, attr, role_attr, with_role};
use crate::avatar::Avatar;
use ui::a11y::{focus_order, Role};

#[test]
fn an_avatar_shows_the_image_and_falls_back_to_initials_when_it_fails() {
    let mut avatar = Avatar::new("https://example.com/ada.png", "Ada Lovelace");
    let image = avatar.view().unwrap();
    assert_eq!(with_role(&image, Role::Image).len(), 1);
    assert_eq!(with_role(&image, Role::Image)[0].name, "Ada Lovelace");
    assert_eq!(role_attr(&image, Role::Image, "src").as_deref(), Some("https://example.com/ada.png"));
    assert_eq!(role_attr(&image, Role::Image, "data-part").as_deref(), Some("avatar"));
    assert_eq!(role_attr(&image, Role::Image, "data-state").as_deref(), Some("image"));
    assert!(focus_order(&image).is_empty(), "a picture is no tab stop");

    avatar.failed();
    let initials = avatar.view().unwrap();
    let found = with_role(&initials, Role::Image);
    assert_eq!(found.len(), 1, "the initials are an image too");
    assert_eq!(found[0].name, "Ada Lovelace", "the name stays");
    assert_eq!(role_attr(&initials, Role::Image, "src"), None);
    assert_eq!(role_attr(&initials, Role::Image, "data-state").as_deref(), Some("initials"));
    let letters = vec![0];
    assert_eq!(attr(&initials, &letters, "data-part").as_deref(), Some("initials"));
    assert_eq!(attr(&initials, &letters, "aria-hidden").as_deref(), Some("true"));
    assert_eq!(at(&initials, &letters).children().len(), 1, "the letters are in the hidden span");
    assert!(with_role(&initials, Role::Text).is_empty(), "the letters are hidden from the tree");

    avatar.retry();
    let again = avatar.view().unwrap();
    assert_eq!(role_attr(&again, Role::Image, "src").as_deref(), Some("https://example.com/ada.png"));
    assert_eq!(role_attr(&again, Role::Image, "data-state").as_deref(), Some("image"));
    assert!(focus_order(&again).is_empty());
}

#[test]
fn initials_are_the_first_letters_of_the_first_and_last_word() {
    let initials = |name: &str| Avatar::new("", name).initials();
    assert_eq!(initials("Ada Lovelace"), "AL");
    assert_eq!(initials("ada"), "A", "one word, one letter");
    assert_eq!(initials("Ada  Byron  Lovelace"), "AL", "extra spaces are ignored");
    assert_eq!(initials("émile zola"), "ÉZ", "uppercased as the language says");
    assert_eq!(initials("ßeta"), "SS", "a letter can uppercase to more than one");
    assert_eq!(initials(""), "?");
    assert_eq!(initials("   "), "?");
}
