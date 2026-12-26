use super::{attr, nodes, with_role};
use crate::data_table::{Cell, DataTable, Order, Words};
use ui::a11y::{focus_order, Role};
use ui::element::Element;

/// City and people: Oslo and lima have as many, Rome has no number.
fn cities() -> DataTable {
    let row = |city: &str, people: i64| vec![Cell::text(city), Cell::number(&format!("{people} k"), people)];
    DataTable::new(
        &["City", "People"],
        vec![row("Oslo", 700), row("lima", 700), vec![Cell::text("Rome")], row("Bonn", 90), row("Quito", 1_800)],
    )
}

fn view(table: &DataTable) -> Element {
    let words = Words { filter: &|column| format!("Filter by {column}"), count: &|rows| format!("{rows} rows") };
    table.view("Cities", &words).unwrap()
}

#[test]
fn a_column_sorts_up_down_and_not_at_all() {
    let mut table = cities();
    table.press(0);
    assert_eq!((table.sorted(), table.shown()), (Some((0, Order::Up)), vec![3, 1, 0, 4, 2]), "case is ignored");
    table.press(0);
    assert_eq!((table.sorted(), table.shown()), (Some((0, Order::Down)), vec![2, 4, 0, 1, 3]));
    table.press(0);
    assert_eq!((table.sorted(), table.shown()), (None, vec![0, 1, 2, 3, 4]), "as given");
    table.press(0);
    table.press(1);
    assert_eq!(table.sorted(), Some((1, Order::Up)), "another column starts over");
    table.press(2);
    assert_eq!(table.sorted(), Some((1, Order::Up)), "no such column");
}

#[test]
fn equal_rows_keep_their_order_and_empty_cells_come_last() {
    let mut table = cities();
    table.press(1);
    assert_eq!(table.shown(), [3, 0, 1, 4, 2], "by number, not by its digits");
    table.press(1);
    assert_eq!(table.shown(), [4, 0, 1, 3, 2], "Oslo before lima, and Rome last, both ways");
    let mut mixed = DataTable::new(&["A"], vec![vec![Cell::text("x")], vec![Cell::number("5", 5)]]);
    mixed.press(0);
    assert_eq!(mixed.shown(), [1, 0], "numbers before texts");
}

#[test]
fn filters_keep_the_rows_that_contain_all_of_them() {
    let mut table = cities();
    table.filter(0, " O");
    assert_eq!(table.shown(), [0, 2, 3, 4]);
    table.filter(1, "00");
    assert_eq!(table.shown(), [0, 4]);
    table.press(1);
    table.press(1);
    assert_eq!(table.shown(), [4, 0], "sorted too");
    table.set_rows(vec![vec![Cell::text("Porto"), Cell::number("200 k", 200)], vec![]]);
    assert_eq!(table.shown(), [0], "new rows under the same filters");
    table.filter(0, "");
    table.filter(1, "");
    table.filter(7, "x");
    assert_eq!(table.shown(), [0, 1], "a short row is filled up");
}

#[test]
fn headers_say_how_they_sort_and_the_count_is_announced() {
    let mut table = cities();
    table.press(1);
    table.press(1);
    table.filter(0, "o");
    let shown = view(&table);
    assert_eq!(with_role(&shown, Role::Table)[0].name, "Cities");
    let headers = with_role(&shown, Role::ColumnHeader);
    let sorts: Vec<_> = headers.iter().map(|header| attr(&shown, &header.path, "aria-sort").unwrap()).collect();
    assert_eq!(sorts, ["none", "descending"]);
    let buttons: Vec<_> = with_role(&shown, Role::Button).into_iter().map(|button| button.name).collect();
    assert_eq!(buttons, ["City", "People"], "sorting works from the keyboard");
    let filters: Vec<_> = with_role(&shown, Role::SearchBox)
        .into_iter()
        .map(|input| (input.name, attr(&shown, &input.path, "value").unwrap()))
        .collect();
    let expected = [("Filter by City", "o"), ("Filter by People", "")];
    assert_eq!(filters, expected.map(|(name, value)| (name.to_string(), value.to_string())));
    assert_eq!(with_role(&shown, Role::Row).len(), 2 + 4);
    let status = &with_role(&shown, Role::Status)[0].path;
    assert!(nodes(&shown).iter().any(|node| node.path.starts_with(status) && node.name == "4 rows"));
    assert_eq!(focus_order(&shown).len(), 4);
}
