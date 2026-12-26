//! A table the user can sort and filter. The name of a column is a button:
//! pressed, it sorts up, then down, then not at all, and the header says
//! which. Rows that are equal keep the order they were given in, up and down
//! alike, and empty cells come last both ways. A filter keeps the rows whose
//! cell contains its text, case ignored.
//!
//! The table holds every row and says which to show, by their index in what
//! it was given, so what the app knows about a row stays with the row.

use crate::part::Part;
use std::cmp::Ordering;
use ui::element::{BuildError, Element};

/// A cell: what it shows and what it is sorted by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    shown: String,
    number: Option<i64>,
}

impl Cell {
    /// Sorted by its text, letter by letter with case ignored.
    pub fn text(shown: &str) -> Cell {
        Cell { shown: shown.to_string(), number: None }
    }

    /// Sorted by `number`: an amount in cents, a date in days.
    pub fn number(shown: &str, number: i64) -> Cell {
        Cell { shown: shown.to_string(), number: Some(number) }
    }

    fn is_empty(&self) -> bool {
        self.number.is_none() && self.shown.trim().is_empty()
    }

    /// Numbers before texts, if a column has both.
    fn compare(&self, other: &Cell) -> Ordering {
        match (self.number, other.number) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => self.shown.to_lowercase().cmp(&other.shown.to_lowercase()),
        }
    }
}

/// Which way a column is sorted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Up,
    Down,
}

/// The words of a table, in the user's language.
pub struct Words<'a> {
    /// The name of the filter of a column: "Filter by city".
    pub filter: &'a dyn Fn(&str) -> String,
    /// How many rows are shown, said after each change: "3 rows".
    pub count: &'a dyn Fn(usize) -> String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataTable {
    columns: Vec<String>,
    rows: Vec<Vec<Cell>>,
    filters: Vec<String>,
    sort: Option<(usize, Order)>,
}

impl DataTable {
    /// A table with these column names and rows, unsorted and unfiltered.
    /// A row with too few cells is filled up with empty ones.
    pub fn new(columns: &[&str], rows: Vec<Vec<Cell>>) -> DataTable {
        let mut table = DataTable {
            columns: columns.iter().map(|name| name.to_string()).collect(),
            rows: Vec::new(),
            filters: vec![String::new(); columns.len()],
            sort: None,
        };
        table.set_rows(rows);
        table
    }

    /// Other rows, under the same sorting and filters.
    pub fn set_rows(&mut self, mut rows: Vec<Vec<Cell>>) {
        for row in &mut rows {
            row.resize(self.columns.len(), Cell::text(""));
        }
        self.rows = rows;
    }

    pub fn sorted(&self) -> Option<(usize, Order)> {
        self.sort
    }

    /// The name of `column` was pressed: up, down, then as given.
    pub fn press(&mut self, column: usize) {
        if column < self.columns.len() {
            self.sort = match self.sort {
                Some((at, Order::Up)) if at == column => Some((column, Order::Down)),
                Some((at, Order::Down)) if at == column => None,
                _ => Some((column, Order::Up)),
            };
        }
    }

    /// The filter of `column` now holds `text`.
    pub fn filter(&mut self, column: usize, text: &str) {
        if let Some(filter) = self.filters.get_mut(column) {
            *filter = text.to_string();
        }
    }

    /// The rows to show, in order.
    pub fn shown(&self) -> Vec<usize> {
        let wanted: Vec<String> = self.filters.iter().map(|text| text.trim().to_lowercase()).collect();
        let passes = |row: &[Cell]| row.iter().zip(&wanted).all(|(cell, text)| cell.shown.to_lowercase().contains(text));
        let mut shown: Vec<usize> = (0..self.rows.len()).filter(|&at| passes(&self.rows[at])).collect();
        if let Some((column, order)) = self.sort {
            // The sort is stable, and turned round by comparison instead of
            // by reversing, so equal rows keep their order both ways.
            shown.sort_by(|&a, &b| {
                let (a, b) = (&self.rows[a][column], &self.rows[b][column]);
                a.is_empty().cmp(&b.is_empty()).then_with(|| match order {
                    Order::Up => a.compare(b),
                    Order::Down => b.compare(a),
                })
            });
        }
        shown
    }

    /// The table, named `label`: the names of the columns, a filter under
    /// each, the rows, and how many there are.
    pub fn view(&self, label: &str, words: &Words) -> Result<Element, BuildError> {
        let shown = self.shown();
        let names = self.columns.iter().enumerate().map(|(at, name)| {
            let sort = match self.sort {
                Some((column, Order::Up)) if column == at => "ascending",
                Some((column, Order::Down)) if column == at => "descending",
                _ => "none",
            };
            Part::new("th", "column")
                .attr("scope", "col")
                .attr("aria-sort", sort)
                .child(Part::new("button", "sort").attr("type", "button").attr("data-state", sort).text(name).build())
                .build()
        });
        let filters = self.columns.iter().zip(&self.filters).map(|(name, text)| {
            let input = Part::new("input", "filter")
                .attr("type", "search")
                .attr("aria-label", (words.filter)(name))
                .attr("value", text)
                .build();
            Part::new("td", "filter-cell").child(input).build()
        });
        let rows = shown.iter().map(|&at| {
            let cells = self.rows[at].iter().map(|cell| Part::new("td", "cell").text(&cell.shown).build());
            Part::new("tr", "row").children(cells).build()
        });
        let head = Part::new("thead", "head")
            .child(Part::new("tr", "columns").children(names).build())
            .child(Part::new("tr", "filters").children(filters).build());
        Part::new("div", "root")
            .child(
                Part::new("table", "table")
                    .attr("aria-label", label)
                    .child(head.build())
                    .child(Part::new("tbody", "rows").children(rows).build())
                    .build(),
            )
            .child(Part::new("div", "status").attr("role", "status").text(&(words.count)(shown.len())).build())
            .build()
    }
}
