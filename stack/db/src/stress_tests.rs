// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Stress tests for the primary-key index and the hot query paths.
//! Every test is deterministic: the random tests use a local xorshift generator.

use std::collections::BTreeMap;

use crate::aggregate;
use crate::engine::{self, Output, Tables};
use crate::parse::{self, Agg};
use crate::store::Database;
use crate::value::Value;

fn run(tables: &mut Tables, sql: &str) -> Result<Output, String> {
    let (statement, wanted) = parse::parse(sql)?;
    assert_eq!(wanted, 0, "{sql}");
    engine::run(tables, &statement, &[])
}

fn run_with(tables: &mut Tables, sql: &str, params: &[Value]) -> Result<Output, String> {
    let (statement, wanted) = parse::parse(sql)?;
    assert_eq!(wanted, params.len(), "{sql}");
    engine::run(tables, &statement, params)
}

fn rows(tables: &mut Tables, sql: &str) -> Vec<Vec<Value>> {
    run(tables, sql).unwrap_or_else(|e| panic!("{sql}: {e}")).rows
}

fn int(n: i64) -> Value { Value::Int(n) }
fn text(s: &str) -> Value { Value::Text(s.into()) }

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }

    fn below(&mut self, n: u64) -> u64 { self.next() % n }
}

fn sql_value(v: Option<i64>) -> String {
    match v { Some(n) => n.to_string(), None => "NULL".into() }
}

// ---- the primary-key index stays true through every kind of change ----

#[test]
fn primary_key_lookups_work_with_every_constant_form() {
    let mut t = Tables::new();
    run(&mut t, "CREATE TABLE item (id INTEGER PRIMARY KEY, name TEXT, amount INTEGER)").unwrap();
    run(&mut t, "INSERT INTO item VALUES (1, 'one', 10), (2, 'two', NULL), (10, 'ten', 30)").unwrap();
    // Parameter on either side, literal, and qualified by the table name.
    for sql in [
        "SELECT name FROM item WHERE id = ?",
        "SELECT name FROM item WHERE ? = id",
        "SELECT name FROM item WHERE id = 10",
        "SELECT name FROM item WHERE item.id = ?",
    ] {
        let params: &[Value] = if sql.contains('?') { &[int(10)] } else { &[] };
        assert_eq!(run_with(&mut t, sql, params).unwrap().rows, vec![vec![text("ten")]], "{sql}");
    }
    // An alias is resolved before the index sees the name.
    assert_eq!(rows(&mut t, "SELECT i.name FROM item i WHERE i.id = 2"), vec![vec![text("two")]]);
    // A key that is absent, a NULL, and an empty result.
    assert!(rows(&mut t, "SELECT name FROM item WHERE id = 99").is_empty());
    assert!(rows(&mut t, "SELECT name FROM item WHERE id = NULL").is_empty());
    // Filters that are not exactly `key = constant` take the ordinary scan.
    assert_eq!(rows(&mut t, "SELECT id FROM item WHERE id = 1 OR id = 2 ORDER BY id"), vec![vec![int(1)], vec![int(2)]]);
    assert_eq!(rows(&mut t, "SELECT id FROM item WHERE id = 1 AND amount = 10"), vec![vec![int(1)]]);
    assert_eq!(rows(&mut t, "SELECT id FROM item WHERE id = 5 - 3"), vec![vec![int(2)]]);
    // A mismatched constant type is still refused as it was before the index.
    let e = run(&mut t, "SELECT name FROM item WHERE id = '1'").unwrap_err();
    assert!(e.contains("can't take"), "{e}");
    // The empty table does not evaluate a row, so a bad type is not an error there.
    run(&mut t, "CREATE TABLE empty_item (id INTEGER PRIMARY KEY)").unwrap();
    assert!(rows(&mut t, "SELECT id FROM empty_item WHERE id = '1'").is_empty());
}

#[test]
fn text_primary_keys_and_extreme_integer_keys_use_the_index() {
    let mut t = Tables::new();
    run(&mut t, "CREATE TABLE word (w TEXT PRIMARY KEY, n INTEGER)").unwrap();
    run(&mut t, "INSERT INTO word VALUES ('alpha', 1), ('beta', 2), ('', 3)").unwrap();
    assert_eq!(run_with(&mut t, "SELECT n FROM word WHERE w = ?", &[text("beta")]).unwrap().rows, vec![vec![int(2)]]);
    assert_eq!(run_with(&mut t, "SELECT n FROM word WHERE ? = w", &[text("")]).unwrap().rows, vec![vec![int(3)]]);
    assert!(run_with(&mut t, "SELECT n FROM word WHERE w = ?", &[text("gamma")]).unwrap().rows.is_empty());
    assert!(run_with(&mut t, "SELECT n FROM word WHERE w = ?", &[int(1)]).is_err());
    assert_eq!(run(&mut t, "UPDATE word SET w = 'gamma' WHERE w = 'alpha'").unwrap().changed, 1);
    assert!(rows(&mut t, "SELECT n FROM word WHERE w = 'alpha'").is_empty());
    assert_eq!(rows(&mut t, "SELECT n FROM word WHERE w = 'gamma'"), vec![vec![int(1)]]);
    assert_eq!(run(&mut t, "DELETE FROM word WHERE w = 'beta'").unwrap().changed, 1);
    assert_eq!(rows(&mut t, "SELECT w FROM word ORDER BY w"), vec![vec![text("")], vec![text("gamma")]]);

    run(&mut t, "CREATE TABLE edge (id INTEGER PRIMARY KEY)").unwrap();
    for id in [i64::MIN, -1, 0, i64::MAX] {
        run_with(&mut t, "INSERT INTO edge VALUES (?)", &[int(id)]).unwrap();
    }
    for id in [i64::MIN, -1, 0, i64::MAX] {
        assert_eq!(run_with(&mut t, "SELECT id FROM edge WHERE id = ?", &[int(id)]).unwrap().rows, vec![vec![int(id)]]);
    }
    assert_eq!(run(&mut t, "UPDATE edge SET id = id + 1 WHERE id = 0").unwrap().changed, 1);
    assert!(rows(&mut t, "SELECT id FROM edge WHERE id = 0").is_empty());
    assert_eq!(rows(&mut t, "SELECT id FROM edge WHERE id = 1"), vec![vec![int(1)]]);
    assert!(run(&mut t, "UPDATE edge SET id = id + 1 WHERE id = 9223372036854775807").is_err());
    assert_eq!(rows(&mut t, "SELECT id FROM edge WHERE id = 9223372036854775807"), vec![vec![int(i64::MAX)]]);
}

#[test]
fn index_survives_failed_statements_and_multi_row_deletes() {
    let mut t = Tables::new();
    run(&mut t, "CREATE TABLE item (id INTEGER PRIMARY KEY, v INTEGER)").unwrap();
    run(&mut t, "INSERT INTO item VALUES (1, 10), (2, 20), (3, 30), (4, 40)").unwrap();

    // A failing INSERT leaves none of its rows and no key behind.
    assert!(run(&mut t, "INSERT INTO item VALUES (5, 50), (6, 60), (1, 99)").is_err());
    assert!(rows(&mut t, "SELECT v FROM item WHERE id = 5").is_empty());
    assert!(rows(&mut t, "SELECT v FROM item WHERE id = 6").is_empty());
    assert_eq!(rows(&mut t, "SELECT v FROM item WHERE id = 1"), vec![vec![int(10)]]);

    // A duplicate key in UPDATE, and a half-way type/overflow failure, change neither rows nor keys.
    assert!(run(&mut t, "UPDATE item SET id = 1 WHERE id = 2").is_err());
    assert_eq!(rows(&mut t, "SELECT v FROM item WHERE id = 2"), vec![vec![int(20)]]);
    assert!(run(&mut t, "UPDATE item SET id = id / 3 WHERE id < 3").is_err());
    assert_eq!(rows(&mut t, "SELECT v FROM item WHERE id = 1"), vec![vec![int(10)]]);
    assert_eq!(rows(&mut t, "SELECT v FROM item WHERE id = 2"), vec![vec![int(20)]]);
    run(&mut t, "UPDATE item SET v = 9223372036854775807 WHERE id = 2").unwrap();
    assert!(run(&mut t, "UPDATE item SET v = v + 1 WHERE id = 2").is_err());
    assert_eq!(rows(&mut t, "SELECT v FROM item WHERE id = 2"), vec![vec![int(i64::MAX)]]);
    assert!(run(&mut t, "DELETE FROM item WHERE id = 1 OR v + 1 = 1").is_err());
    assert_eq!(rows(&mut t, "SELECT v FROM item WHERE id = 1"), vec![vec![int(10)]]);

    // Deleting by a non-key condition shifts rows; every remaining key still finds its new row.
    assert_eq!(run(&mut t, "DELETE FROM item WHERE v < 35").unwrap().changed, 2);
    assert!(rows(&mut t, "SELECT v FROM item WHERE id = 1").is_empty());
    assert_eq!(rows(&mut t, "SELECT v FROM item WHERE id = 2"), vec![vec![int(i64::MAX)]]);
    assert!(rows(&mut t, "SELECT v FROM item WHERE id = 3").is_empty());
    assert_eq!(rows(&mut t, "SELECT v FROM item WHERE id = 4"), vec![vec![int(40)]]);
    // The same key can be inserted again after its row is gone.
    run(&mut t, "INSERT INTO item VALUES (1, 11)").unwrap();
    assert_eq!(rows(&mut t, "SELECT v FROM item WHERE id = 1"), vec![vec![int(11)]]);

    // Moving every key in one statement updates the index after all old keys are removed.
    run(&mut t, "UPDATE item SET id = id + 10").unwrap();
    for old in [1, 2, 3, 4] {
        assert!(rows(&mut t, format!("SELECT v FROM item WHERE id = {old}").as_str()).is_empty());
    }
    assert_eq!(rows(&mut t, "SELECT id, v FROM item WHERE id = 11"), vec![vec![int(11), int(11)]]);
    assert_eq!(rows(&mut t, "SELECT id, v FROM item WHERE id = 12"), vec![vec![int(12), int(i64::MAX)]]);
    assert_eq!(rows(&mut t, "SELECT id, v FROM item WHERE id = 14"), vec![vec![int(14), int(40)]]);
    assert_eq!(rows(&mut t, "SELECT id FROM item ORDER BY id"), vec![vec![int(11)], vec![int(12)], vec![int(14)]]);
}

#[test]
fn indexed_rows_work_with_aggregates_having_and_limits() {
    let mut t = Tables::new();
    run(&mut t, "CREATE TABLE item (id INTEGER PRIMARY KEY, v INTEGER)").unwrap();
    run(&mut t, "INSERT INTO item VALUES (1, 10), (2, NULL), (3, 30)").unwrap();
    assert_eq!(
        run_with(&mut t, "SELECT sum(v), count(v), count(*) FROM item WHERE id = ?", &[int(1)]).unwrap().rows,
        vec![vec![int(10), int(1), int(1)]]
    );
    assert_eq!(
        run_with(&mut t, "SELECT count(*) FROM item WHERE id = ? HAVING count(*) > 0", &[int(2)]).unwrap().rows,
        vec![vec![int(1)]]
    );
    assert_eq!(
        run_with(&mut t, "SELECT v FROM item WHERE id = ? ORDER BY v DESC LIMIT 0", &[int(1)]).unwrap().rows,
        Vec::<Vec<Value>>::new()
    );
    assert_eq!(
        run_with(&mut t, "SELECT v FROM item WHERE id = ? ORDER BY v LIMIT 5 OFFSET 1", &[int(1)]).unwrap().rows,
        Vec::<Vec<Value>>::new()
    );
    // No primary key: the same equality still works, through the ordinary scan.
    run(&mut t, "CREATE TABLE plain (x INTEGER, y INTEGER)").unwrap();
    run(&mut t, "INSERT INTO plain VALUES (1, 7), (2, 8)").unwrap();
    assert_eq!(rows(&mut t, "SELECT y FROM plain WHERE x = 1"), vec![vec![int(7)]]);
    assert_eq!(run(&mut t, "DELETE FROM plain WHERE x = 1").unwrap().changed, 1);
    assert_eq!(rows(&mut t, "SELECT x FROM plain ORDER BY x"), vec![vec![int(2)]]);
}

#[test]
fn index_is_rebuilt_after_commit_and_reopen() {
    let dir = std::env::temp_dir().join(format!("db-stress-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("stress.db");
    let mut db = Database::open(&path).unwrap();
    db.execute("CREATE TABLE t (id INTEGER PRIMARY KEY, v INTEGER)", &[]).unwrap();
    db.execute("INSERT INTO t VALUES (1, 10), (2, 20), (3, 30)", &[]).unwrap();
    db.execute("DELETE FROM t WHERE id = 2", &[]).unwrap();
    db.execute("UPDATE t SET id = 30 WHERE id = 3", &[]).unwrap();
    drop(db);

    let mut db = Database::open(&path).unwrap();
    assert_eq!(db.execute("SELECT v FROM t WHERE id = 30", &[]).unwrap().rows, vec![vec![int(30)]]);
    assert!(db.execute("SELECT v FROM t WHERE id = 2", &[]).unwrap().rows.is_empty());
    db.execute("BEGIN", &[]).unwrap();
    db.execute("UPDATE t SET v = 99 WHERE id = 30", &[]).unwrap();
    db.execute("INSERT INTO t VALUES (2, 22)", &[]).unwrap();
    db.execute("COMMIT", &[]).unwrap();
    drop(db);
    let mut db = Database::open(&path).unwrap();
    assert_eq!(db.execute("SELECT v FROM t WHERE id = 2", &[]).unwrap().rows, vec![vec![int(22)]]);
    assert_eq!(db.execute("SELECT v FROM t WHERE id = 30", &[]).unwrap().rows, vec![vec![int(99)]]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn random_operations_match_a_plain_model() {
    type Row = (Option<i64>, String);
    type Model = BTreeMap<i64, Row>;
    fn expected(model: &Model) -> Vec<Vec<Value>> {
        model.iter().map(|(&id, (v, s))| vec![int(id), v.map_or(Value::Null, int), text(s)]).collect()
    }
    fn point(tables: &mut Tables, id: i64) -> Vec<Vec<Value>> {
        run_with(tables, "SELECT v, s FROM t WHERE id = ?", &[int(id)]).unwrap().rows
    }
    fn expected_point(model: &Model, id: i64) -> Vec<Vec<Value>> {
        model.get(&id).map(|(v, s)| vec![vec![v.map_or(Value::Null, int), text(s)]]).unwrap_or_default()
    }

    const SEEDS: [u64; 3] = [0x9e3779b97f4a7c15, 0xd1b54a32d192ed03, 0x94d049bb133111eb];
    for seed in SEEDS {
        let mut t = Tables::new();
        run(&mut t, "CREATE TABLE t (id INTEGER PRIMARY KEY, v INTEGER, s TEXT)").unwrap();
        let mut model = Model::new();
        for id in 0..40i64 {
            let v = Some(id * 10 - 100);
            let s = format!("r{id}");
            run(&mut t, &format!("INSERT INTO t VALUES ({id}, {}, '{s}')", sql_value(v))).unwrap();
            model.insert(id, (v, s));
        }
        let mut rng = Rng(seed);
        for step in 0..1500u32 {
            let todo = rng.below(100);
            let context = format!("seed {seed:#x}, step {step}");
            if todo < 26 {
                let id = rng.below(72) as i64;
                let v = if rng.below(4) == 0 { None } else { Some(rng.below(2001) as i64 - 1000) };
                let s = format!("t{}", rng.below(20));
                let result = run(&mut t, &format!("INSERT INTO t VALUES ({id}, {}, '{s}')", sql_value(v)));
                if model.contains_key(&id) {
                    assert!(result.is_err(), "{context}: duplicate insert must fail");
                } else {
                    assert_eq!(result.unwrap().changed, 1, "{context}");
                    model.insert(id, (v, s));
                }
            } else if todo < 48 {
                let id = rng.below(72) as i64;
                let v = if rng.below(4) == 0 { None } else { Some(rng.below(2001) as i64 - 1000) };
                let result = run(&mut t, &format!("UPDATE t SET v = {} WHERE id = {id}", sql_value(v)));
                assert_eq!(result.unwrap().changed, usize::from(model.contains_key(&id)), "{context}");
                if let Some((slot, _)) = model.get_mut(&id) { *slot = v; }
            } else if todo < 61 {
                let id = rng.below(72) as i64;
                let delta = if rng.below(25) == 0 { i64::MAX } else { rng.below(5) as i64 - 2 };
                let result = run(&mut t, &format!("UPDATE t SET v = v + {delta} WHERE id = {id}"));
                match model.get_mut(&id) {
                    None => assert_eq!(result.unwrap().changed, 0, "{context}"),
                    Some((None, _)) => assert_eq!(result.unwrap().changed, 1, "{context}"),
                    Some((slot, _)) => {
                        let old = slot.expect("the match said it is some");
                        if let Some(next) = old.checked_add(delta) {
                            assert_eq!(result.unwrap().changed, 1, "{context}");
                            *slot = Some(next);
                        } else {
                            assert!(result.is_err(), "{context}: overflow must fail");
                        }
                    }
                }
            } else if todo < 80 {
                let old = rng.below(72) as i64;
                let new = rng.below(72) as i64;
                let result = run(&mut t, &format!("UPDATE t SET id = {new} WHERE id = {old}"));
                if let Some(row) = model.get(&old).cloned() {
                    if new != old && model.contains_key(&new) {
                        assert!(result.is_err(), "{context}: moving onto an existing key must fail");
                    } else {
                        assert_eq!(result.unwrap().changed, 1, "{context}");
                        if new != old {
                            model.remove(&old);
                            model.insert(new, row);
                        }
                    }
                } else {
                    assert_eq!(result.unwrap().changed, 0, "{context}");
                }
            } else if todo < 95 {
                let id = rng.below(72) as i64;
                let result = run(&mut t, &format!("DELETE FROM t WHERE id = {id}"));
                assert_eq!(result.unwrap().changed, usize::from(model.remove(&id).is_some()), "{context}");
            } else {
                let threshold = rng.below(2001) as i64 - 1000;
                let before = model.len();
                let result = run(&mut t, &format!("DELETE FROM t WHERE v < {threshold}"));
                model.retain(|_, (v, _)| v.map_or(true, |x| x >= threshold));
                assert_eq!(result.unwrap().changed, before - model.len(), "{context}");
            }

            assert_eq!(rows(&mut t, "SELECT id, v, s FROM t ORDER BY id"), expected(&model), "{context}");
            if step % 3 == 0 {
                let id = rng.below(72) as i64;
                assert_eq!(point(&mut t, id), expected_point(&model, id), "{context}: point lookup {id}");
                let reversed = run_with(&mut t, "SELECT v, s FROM t WHERE ? = id", &[int(id)]).unwrap().rows;
                assert_eq!(reversed, expected_point(&model, id), "{context}: reversed lookup {id}");
            }
        }
        for id in 0..72 {
            assert_eq!(point(&mut t, id), expected_point(&model, id), "seed {seed:#x}: final point lookup {id}");
        }
    }
}

// ---- top-N ORDER BY keeps the stable order of the full sort ----

#[test]
fn order_by_limit_returns_the_same_stable_rows_as_a_full_sort() {
    let mut t = Tables::new();
    run(&mut t, "CREATE TABLE t (id INTEGER PRIMARY KEY, k INTEGER)").unwrap();
    run(&mut t, "INSERT INTO t VALUES (1, 2), (2, 1), (3, 2), (4, 1), (5, 2), (6, 1)").unwrap();
    let asc = vec![vec![int(2)], vec![int(4)], vec![int(6)], vec![int(1)], vec![int(3)], vec![int(5)]];
    let desc = vec![vec![int(1)], vec![int(3)], vec![int(5)], vec![int(2)], vec![int(4)], vec![int(6)]];
    for (order, all) in [("ASC", &asc), ("DESC", &desc)] {
        for limit in [0usize, 1, 2, 3, 5, 6, 7, 100] {
            let want: Vec<Vec<Value>> = all.iter().take(limit).cloned().collect();
            let got = rows(&mut t, &format!("SELECT id FROM t ORDER BY k {order} LIMIT {limit}"));
            assert_eq!(got, want, "{order} LIMIT {limit}");
        }
    }
    for (limit, offset) in [(1usize, 1usize), (2, 2), (2, 4), (0, 2), (4, 10)] {
        let want: Vec<Vec<Value>> = asc.iter().skip(offset).take(limit).cloned().collect();
        let got = rows(&mut t, &format!("SELECT id FROM t ORDER BY k ASC LIMIT {limit} OFFSET {offset}"));
        assert_eq!(got, want, "LIMIT {limit} OFFSET {offset}");
    }
    // Two sort keys, one descending, with ties on the first.
    assert_eq!(
        rows(&mut t, "SELECT id FROM t ORDER BY k DESC, id DESC LIMIT 3"),
        vec![vec![int(5)], vec![int(3)], vec![int(1)]]
    );
}

// ---- grouped predicates and the column aggregate fast paths ----

#[test]
fn grouped_predicates_keep_three_valued_logic_and_type_errors() {
    let mut t = Tables::new();
    run(&mut t, "CREATE TABLE g (x INTEGER, y INTEGER, s TEXT)").unwrap();
    run(&mut t, "INSERT INTO g VALUES (1, 10, 'a'), (2, NULL, NULL), (1, NULL, 'c'), (2, 20, 'd'), (NULL, 30, 'e'), (1, 20, 'f')").unwrap();
    // The NOT / AND / OR rules are the same in a grouped query's WHERE.
    assert_eq!(rows(&mut t, "SELECT count(*), sum(y) FROM g WHERE y > 10 OR x = 1"), vec![vec![int(5), int(80)]]);
    assert_eq!(rows(&mut t, "SELECT sum(x), count(*) FROM g WHERE NOT (y > 10 AND x = 1)"), vec![vec![int(5), int(3)]]);
    assert_eq!(rows(&mut t, "SELECT count(*) FROM g WHERE y = NULL"), vec![vec![int(0)]]);
    assert_eq!(
        rows(&mut t, "SELECT x, count(*) FROM g WHERE y IS NULL GROUP BY x ORDER BY x"),
        vec![vec![int(1), int(1)], vec![int(2), int(1)]]
    );
    assert!(run(&mut t, "SELECT count(*) FROM g WHERE y > 'z'").unwrap_err().contains("can't take"));
    // MIN and MAX over TEXT use the column fold; NULLs are skipped.
    assert_eq!(rows(&mut t, "SELECT min(s), max(s), count(s) FROM g"), vec![vec![text("a"), text("f"), int(5)]]);
    // More than one grouping expression still uses the vector of keys.
    assert_eq!(
        rows(&mut t, "SELECT x, s, count(*), sum(y), min(y), max(y) FROM g GROUP BY x, s ORDER BY x, s"),
        vec![
            vec![Value::Null, text("e"), int(1), int(30), int(30), int(30)],
            vec![int(1), text("a"), int(1), int(10), int(10), int(10)],
            vec![int(1), text("c"), int(1), Value::Null, Value::Null, Value::Null],
            vec![int(1), text("f"), int(1), int(20), int(20), int(20)],
            vec![int(2), Value::Null, int(1), Value::Null, Value::Null, Value::Null],
            vec![int(2), text("d"), int(1), int(20), int(20), int(20)],
        ]
    );
}

#[test]
fn direct_column_fold_agrees_with_the_value_fold() {
    let mut rng = Rng(0x6a09e667f3bcc909);
    for _ in 0..200 {
        let len = rng.below(20) as usize;
        let mut rows: Vec<Vec<Value>> = Vec::new();
        let values: Vec<Value> = (0..len)
            .map(|_| match rng.below(7) {
                0 | 1 => Value::Null,
                2 => Value::Int(-(rng.below(1000) as i64)),
                3 => Value::Int(rng.below(1000) as i64),
                4 => Value::Int(i64::MAX),
                5 => Value::Int(i64::MIN),
                _ => Value::Text(format!("s{}", rng.below(5))),
            })
            .collect();
        rows.extend(values.iter().cloned().map(|v| vec![v]));
        let refs: Vec<&[Value]> = rows.iter().map(Vec::as_slice).collect();
        for agg in [Agg::Min, Agg::Max] {
            let want = aggregate::fold(agg, values.iter().cloned().map(Ok)).unwrap();
            assert_eq!(aggregate::fold_column(agg, &refs, 0).unwrap(), want, "{agg:?}");
        }
        let numeric: Vec<Value> = values.iter().filter(|v| !matches!(v, Value::Text(_))).cloned().collect();
        let rows_n: Vec<Vec<Value>> = numeric.iter().cloned().map(|v| vec![v]).collect();
        let refs_n: Vec<&[Value]> = rows_n.iter().map(Vec::as_slice).collect();
        for agg in [Agg::Sum, Agg::Avg] {
            let want = aggregate::fold(agg, numeric.iter().cloned().map(Ok));
            let got = aggregate::fold_column(agg, &refs_n, 0);
            match (want, got) {
                (Ok(a), Ok(b)) => assert_eq!(a, b, "{agg:?}"),
                (Err(a), Err(b)) => assert_eq!(a, b, "{agg:?}"),
                other => panic!("fold and fold_column disagree: {other:?}"),
            }
        }
    }
}

#[test]
fn grouped_queries_match_a_map_model() {
    let mut t = Tables::new();
    run(&mut t, "CREATE TABLE g (k INTEGER, v INTEGER)").unwrap();
    let data: [(i64, Option<i64>); 6] = [(1, Some(10)), (2, Some(5)), (1, None), (2, Some(7)), (3, Some(12)), (1, Some(3))];
    for (k, v) in data {
        run(&mut t, &format!("INSERT INTO g VALUES ({k}, {})", sql_value(v))).unwrap();
    }
    assert_eq!(
        rows(&mut t, "SELECT k, count(*), count(v), sum(v), avg(v), min(v), max(v) FROM g GROUP BY k ORDER BY k"),
        vec![
            vec![int(1), int(3), int(2), int(13), int(6), int(3), int(10)],
            vec![int(2), int(2), int(2), int(12), int(6), int(5), int(7)],
            vec![int(3), int(1), int(1), int(12), int(12), int(12), int(12)],
        ]
    );
}
