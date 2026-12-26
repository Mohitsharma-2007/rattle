// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0
// Modified by RattleX Contributors, 2026.

//! The interface object: what a module tells its importers of its names. A row names another row of the object by its place in `globals`, and
//! anything else by its stable name.

use crate::span::Relative;
use serde_json::{Map, Value, json};

const BESIDE_A_CHILD: &str = "beside-a-child";
const TAKES: &str = "takes";
const TAKEN_AT: &str = "taken-at";
const BLOCKS: &str = "blocks";

/// Of a row's spelling, or of the module that a row denotes: what stands before the blank and what behind. A row of a named block is spelled `X f`, and the block `X` of `lib.M` is `lib.M X`.
pub fn at_the_blank(it: &str) -> Option<(&str, &str)> {
    it.split_once(' ')
}

fn list<'v>(v: &'v Value, key: &str) -> Result<&'v [Value], String> {
    (v.get(key).and_then(Value::as_array))
        .map(Vec::as_slice)
        .ok_or_else(|| format!("missing {key}"))
}

fn any(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn string(v: &Value) -> Result<String, String> {
    (v.as_str().map(str::to_string)).ok_or_else(|| format!("not a string: {v}"))
}

fn place(v: &Value) -> Result<usize, String> {
    let n = v.as_u64().ok_or("not an index")?;
    usize::try_from(n).map_err(|_| format!("index out of range: {n}"))
}

fn count32(v: &Value, what: &'static str) -> Result<u32, String> {
    let n = v.as_u64().ok_or(what)?;
    u32::try_from(n).map_err(|_| format!("{what} out of range: {n}"))
}

fn mark(row: &Value, key: &str) -> Result<bool, String> {
    (row[key].as_bool()).ok_or_else(|| format!("a row without `{key}`"))
}

/// What a name passes to the module that it is taken from, as text.
fn passes(v: Option<&Value>) -> Result<Option<String>, String> {
    let text = |v: &Value| string(v).map_err(|_| format!("passes {v}"));
    v.map(text).transpose()
}

/// A place as a file has it: two numbers for bytes, one for a ticket.
pub trait AsJson: Sized {
    fn json(self) -> Value;
    fn of_json(v: &Value) -> Option<Self>;
}

impl AsJson for Relative {
    fn json(self) -> Value {
        match self {
            Relative::Bytes(from, to) => json!([from, to]),
            Relative::Ticket(k) => json!([k]),
        }
    }

    fn of_json(v: &Value) -> Option<Relative> {
        let number = |v: &Value| u32::try_from(v.as_u64()?).ok();
        match v.as_array()?.as_slice() {
            [from, to] => Some(Relative::Bytes(number(from)?, number(to)?)),
            [k] => Some(Relative::Ticket(number(k)?)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Assoc {
    Non,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fixity {
    pub assoc: Assoc,
    pub level: u32,
}

impl Fixity {
    pub fn json(self) -> Value {
        let assoc = match self.assoc {
            Assoc::Non => "non",
            Assoc::Left => "left",
            Assoc::Right => "right",
        };
        json!([assoc, self.level])
    }

    /// `null` is no fixity; a row of any other shape is refused.
    pub fn of_json(v: &Value) -> Result<Option<Fixity>, String> {
        if v.is_null() {
            return Ok(None);
        }
        let [assoc, level] = v.as_array().map(Vec::as_slice).ok_or("fixity")? else {
            return Err(format!("fixity {v}"));
        };
        let assoc = match assoc.as_str() {
            Some("non") => Assoc::Non,
            Some("left") => Assoc::Left,
            Some("right") => Assoc::Right,
            _ => return Err(format!("fixity assoc {assoc}")),
        };
        let level = count32(level, "fixity level")?;
        Ok(Some(Fixity { assoc, level }))
    }
}

/// An implicit place of a signature: `{x}`, or `⦃x⦄`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binder {
    pub name: String,
    pub instance: bool,
}

impl Binder {
    pub fn json(self) -> Value {
        match self.instance {
            true => json!({"instance": self.name}),
            false => self.name.into(),
        }
    }

    pub fn of_json(v: &Value) -> Option<Binder> {
        let instance = v.get("instance");
        Some(Binder {
            name: instance.unwrap_or(v).as_str()?.to_string(),
            instance: instance.is_some(),
        })
    }
}

/// How an implicit place is determined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Determined {
    /// with a bit for each later place that determines it exactly
    ByArguments(u64),
    ByResult,
}

impl Determined {
    // (The bits stand in the same string: a parsed interface stays in memory, and a key and an array for each row raised the peak.)
    fn json(self) -> Value {
        match self {
            Determined::ByArguments(0) => json!("args"),
            Determined::ByArguments(bits) => json!(format!("args:{bits}")),
            Determined::ByResult => json!("result"),
        }
    }

    fn of_json(v: &Value) -> Result<Option<Determined>, String> {
        Ok(match (v, v.as_str()) {
            (Value::Null, _) => None,
            (_, Some("args")) => Some(Determined::ByArguments(0)),
            (_, Some("result")) => Some(Determined::ByResult),
            (_, told) => {
                let bits = told.and_then(|told| told.strip_prefix("args:")?.parse().ok());
                Some(Determined::ByArguments(bits.ok_or("determined")?))
            }
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Def,
    Sort,
    Con {
        sort: usize,
    },
    Record,
    Field {
        record: usize,
        index: u32,
        fixity: Option<Fixity>,
        public: bool,
        /// the record's body opens it; whether with `pub`
        opened: Option<bool>,
    },
    Lifted,
    Set,
    Bundle,
}

impl Kind {
    fn json(self) -> Value {
        match self {
            Kind::Def => json!("def"),
            Kind::Sort => json!("sort"),
            Kind::Con { sort } => json!({"con": sort}),
            Kind::Record => json!("record"),
            Kind::Field {
                record,
                index,
                fixity,
                public,
                opened,
            } => {
                let mut row = json!({"field": record, "index": index, "fixity": fixity.map(Fixity::json), "pub": public});
                if let Some(public) = opened {
                    row["opened"] = json!(public);
                }
                row
            }
            Kind::Lifted => json!("lifted"),
            Kind::Set => json!("set"),
            Kind::Bundle => json!("bundle"),
        }
    }

    fn of_json(v: &Value) -> Result<Kind, String> {
        Ok(match v {
            Value::String(k) if k == "def" => Kind::Def,
            Value::String(k) if k == "sort" => Kind::Sort,
            Value::String(k) if k == "record" => Kind::Record,
            Value::String(k) if k == "lifted" => Kind::Lifted,
            Value::String(k) if k == "set" => Kind::Set,
            Value::String(k) if k == "bundle" => Kind::Bundle,
            Value::Object(o) if o.contains_key("con") => Kind::Con {
                sort: place(&o["con"])?,
            },
            Value::Object(o) if o.contains_key("field") => Kind::Field {
                record: place(&o["field"])?,
                index: count32(&v["index"], "a field without its index")?,
                fixity: Fixity::of_json(&v["fixity"])?,
                public: v["pub"].as_bool().ok_or("a field without its mark")?,
                opened: v["opened"].as_bool(),
            },
            other => return Err(format!("kind {other}")),
        })
    }
}

/// The kernel's item for which a row stands, by its name. A data declaration goes by its first sort's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StandsFor {
    Def(String),
    Sealed(String),
    Field(String),
    Sort {
        data: String,
        sort: u32,
    },
    Con {
        data: String,
        con: u32,
    },
    Record(String),
    /// nothing: the members are the row's own
    Set,
    /// nothing: the declaration was not admitted
    Unadmitted,
}

impl StandsFor {
    fn json(self) -> Value {
        match self {
            StandsFor::Def(name) => json!({"def": name}),
            StandsFor::Sealed(name) => json!({"sealed": name}),
            StandsFor::Field(name) => json!({"fieldfn": name}),
            StandsFor::Sort { data, sort } => json!({"sort": sort, "data": data}),
            StandsFor::Con { data, con } => json!({"con": con, "data": data}),
            StandsFor::Record(name) => json!({"record": name}),
            StandsFor::Set => json!({"set": true}),
            StandsFor::Unadmitted => json!({"unadmitted": true}),
        }
    }

    fn of_json(v: &Value) -> Result<StandsFor, String> {
        let number = |key: &'static str| count32(&v[key], key);
        Ok(if let Some(name) = v.get("def") {
            StandsFor::Def(string(name)?)
        } else if let Some(name) = v.get("sealed") {
            StandsFor::Sealed(string(name)?)
        } else if let Some(name) = v.get("fieldfn") {
            StandsFor::Field(string(name)?)
        } else if v.get("sort").is_some() {
            let (data, sort) = (string(&v["data"])?, number("sort")?);
            StandsFor::Sort { data, sort }
        } else if v.get("con").is_some() {
            let (data, con) = (string(&v["data"])?, number("con")?);
            StandsFor::Con { data, con }
        } else if let Some(name) = v.get("record") {
            StandsFor::Record(string(name)?)
        } else if v.get("set").is_some() {
            StandsFor::Set
        } else if v.get("unadmitted").is_some() {
            StandsFor::Unadmitted
        } else {
            return Err(format!("kernel {v}"));
        })
    }
}

/// What the reader of names knows of a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declared {
    /// a field's is its bare name
    pub name: String,
    pub kind: Kind,
    /// [`site`]
    pub site: Option<Relative>,
}

impl Declared {
    pub fn of_json(row: &Value) -> Result<Declared, String> {
        let name = (row.get("scope_name").unwrap_or(&row["name"]).as_str())
            .ok_or_else(|| format!("a row without a name: {row}"))?
            .to_string();
        let (kind, site) = (Kind::of_json(&row["kind"])?, site(row)?);
        Ok(Declared { name, kind, site })
    }
}

/// Where a row's name is declared. `None`: it does not say.
pub fn site(row: &Value) -> Result<Option<Relative>, String> {
    if !matches!(row["span"].as_array().map(Vec::len), Some(1 | 2)) {
        return Ok(None);
    }
    (Relative::of_json(&row["span"]).map(Some))
        .ok_or_else(|| format!("a span out of range: {}", row["span"]))
}

/// A member of a `ruleset`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    /// [`Use::home`]
    pub home: usize,
    /// it is used from right to left
    pub back: bool,
    pub passes: Option<String>,
}

/// The least value of a level parameter: a number, and earlier parameters with what is added to each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtLeast {
    pub parameter: u32,
    pub number: u64,
    pub summands: Vec<(u32, u64)>,
}

/// A name in the list of a record's `open` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lent {
    pub name: String,
    /// the labels that lead to what it names
    pub way: Vec<String>,
    pub fixity: Option<Fixity>,
}

/// The rest of a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Global {
    pub name: String,
    pub stands_for: StandsFor,
    pub levels: Vec<String>,
    pub at_least: Vec<AtLeast>,
    pub telescope: Vec<Option<Binder>>,
    pub determined: Vec<Option<Determined>>,
    /// the `module _` blocks around it: each one's number, and how many levels and parameters it binds
    pub blocks: Vec<[u32; 3]>,
    pub set: Vec<Member>,
    pub lends: Vec<Lent>,
    pub unfoldable: bool,
    pub private: bool,
    pub axiom: bool,
    pub pattern: bool,
    pub instance: bool,
}

impl Global {
    fn json(self, declared: Declared) -> Value {
        let passes = (self.set.iter().any(|it| it.passes.is_some())).then(|| {
            Value::from_iter(
                self.set
                    .iter()
                    .map(|it| it.passes.clone().unwrap_or_default()),
            )
        });
        let mut row = json!({
            "name": self.name,
            "scope_name": declared.name,
            "kind": declared.kind.json(),
            "span": declared.site.map(Relative::json),
            "kernel": self.stands_for.json(),
            "levels": self.levels,
            "telescope": Value::from_iter(self.telescope.into_iter().map(|it| it.map(Binder::json))),
            "determined": Value::from_iter(self.determined.into_iter().map(|it| it.map(Determined::json))),
            "module": self.blocks,
            "set": Value::from_iter(self.set.iter().map(|it| json!([it.name, it.back]))),
            "unfoldable": self.unfoldable,
            "private": self.private,
            "axiom": self.axiom,
            "pattern": self.pattern,
        });
        if self.instance {
            row["instance"] = true.into();
        }
        if let Some(passes) = passes {
            row["set-at"] = passes;
        }
        if !self.set.is_empty() {
            row["set-homes"] = self.set.iter().map(|it| it.home).collect();
        }
        if !self.at_least.is_empty() {
            let each = |it: AtLeast| json!([it.parameter, it.number, it.summands]);
            row["at-least"] = self.at_least.into_iter().map(each).collect();
        }
        if !self.lends.is_empty() {
            let each = |it: Lent| json!([it.name, it.way, it.fixity.map(Fixity::json)]);
            row["lends"] = self.lends.into_iter().map(each).collect();
        }
        row
    }

    pub fn of_json(row: &Value) -> Result<Global, String> {
        let member = |(k, it): (usize, &Value)| {
            let it = it
                .as_array()
                .filter(|it| it.len() == 2)
                .ok_or("set entry")?;
            Ok::<_, String>(Member {
                name: string(&it[0])?,
                home: place(&row["set-homes"][k])?,
                back: it[1].as_bool().ok_or("set entry's direction")?,
                passes: passes(row["set-at"].get(k))?,
            })
        };
        let block = |it: &Value| {
            let it = it.as_array().filter(|it| it.len() == 3).ok_or("block")?;
            let number = |k: usize| count32(&it[k], ["b", "l", "p"][k]);
            Ok::<_, String>([number(0)?, number(1)?, number(2)?])
        };
        let at_least = |it: &Value| {
            let (parameter, number, summands) = serde_json::from_value(it.clone()).ok()?;
            Some(AtLeast {
                parameter,
                number,
                summands,
            })
        };
        let lent = |it: &Value| {
            let (name, way, fixity): (_, _, Value) =
                serde_json::from_value(it.clone()).map_err(|_| "lends")?;
            let fixity = Fixity::of_json(&fixity)?;
            Ok::<_, String>(Lent { name, way, fixity })
        };
        let says = |key: &'static str| row[key].as_bool().ok_or(key);
        Ok(Global {
            name: string(&row["name"])?,
            stands_for: StandsFor::of_json(&row["kernel"])?,
            set: (list(row, "set")?.iter().enumerate().map(member)).collect::<Result<_, _>>()?,
            axiom: says("axiom")?,
            levels: (list(row, "levels")?.iter().map(string)).collect::<Result<_, _>>()?,
            telescope: (list(row, "telescope")?.iter().map(Binder::of_json)).collect(),
            determined: (list(row, "determined")?.iter().map(Determined::of_json))
                .collect::<Result<_, _>>()?,
            blocks: (list(row, "module")?.iter().map(block)).collect::<Result<_, _>>()?,
            at_least: (any(&row["at-least"]).map(at_least).collect::<Option<_>>())
                .ok_or("at-least")?,
            unfoldable: says("unfoldable")?,
            private: says("private")?,
            pattern: says("pattern")?,
            instance: row["instance"] == true,
            lends: any(&row["lends"]).map(lent).collect::<Result<_, _>>()?,
        })
    }
}

/// A row of the module's table for what it declares itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    pub spelling: String,
    pub global: usize,
    pub fixity: Option<Fixity>,
    pub public: bool,
    pub unfoldable: bool,
    /// of a row that a `use` line has made for an item of a named block: what it passes
    pub passes: Option<String>,
    /// passed on without `unfoldable`, so modules below do not unfold by this row
    pub shut: bool,
}

impl Export {
    fn json(self) -> Value {
        let mut row = json!({"spelling": self.spelling, "global": self.global, "fixity": self.fixity.map(Fixity::json), "pub": self.public, "unfoldable": self.unfoldable});
        if let Some(passes) = self.passes {
            row["at"] = passes.into();
        }
        if self.shut {
            row["shut"] = true.into();
        }
        row
    }

    /// The place alone, which is held to the rows before the rest is read.
    pub fn place_in(row: &Value) -> Result<usize, String> {
        place(&row["global"])
    }

    pub fn of_json(row: &Value) -> Result<Export, String> {
        Ok(Export {
            global: place(&row["global"])?,
            spelling: string(&row["spelling"])?,
            fixity: Fixity::of_json(&row["fixity"])?,
            unfoldable: mark(row, "unfoldable")?,
            public: mark(row, "pub")?,
            passes: passes(row.get("at"))?,
            shut: row["shut"] == true,
        })
    }
}

/// A row for what a `use` line brought.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub spelling: String,
    pub of: String,
    /// Four times the byte length of the declaring module's name, plus 1 if it was not admitted, 2 for a set, 3 for a tactic. `of` alone can come to name another row.
    pub home: usize,
    pub fixity: Option<Fixity>,
    pub public: bool,
    pub unfoldable: bool,
    pub passes: Option<String>,
}

impl Use {
    fn json(self) -> Value {
        let mut row = json!({"spelling": self.spelling, "of": self.of, "home": self.home, "fixity": self.fixity.map(Fixity::json), "pub": self.public, "unfoldable": self.unfoldable});
        if let Some(passes) = self.passes {
            row["at"] = passes.into();
        }
        row
    }

    /// Of a row that is not `pub`, all that a reader from outside goes by.
    pub fn hidden_spelling(row: &Value) -> Result<Option<String>, String> {
        let hidden = || string(&row["of"]).and(string(&row["spelling"]));
        (!mark(row, "pub")?).then(hidden).transpose()
    }

    pub fn of_json(row: &Value) -> Result<Use, String> {
        Ok(Use {
            spelling: string(&row["spelling"])?,
            of: string(&row["of"])?,
            home: place(&row["home"])?,
            fixity: Fixity::of_json(&row["fixity"])?,
            public: mark(row, "pub")?,
            unfoldable: mark(row, "unfoldable")?,
            passes: passes(row.get("at"))?,
        })
    }
}

/// A row that denotes a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    pub spelling: String,
    pub of: String,
    pub public: bool,
}

impl Module {
    pub fn of_json(row: &Value) -> Result<Module, String> {
        let row = (row.as_array().filter(|it| it.len() == 3)).ok_or("modules: not a triple")?;
        Ok(Module {
            spelling: string(&row[0])?,
            of: string(&row[1])?,
            public: row[2].as_bool().ok_or("modules: the mark")?,
        })
    }
}

/// The definitions that were derived for a sort, by their names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Derived {
    pub data: String,
    pub sort: u32,
    /// by the constructor's place in the signature
    pub ap: Vec<(u32, String)>,
    /// of the same constructors: the helpers, each with its dependent place
    pub tails: Vec<(u32, Vec<(usize, String)>)>,
    /// under the keys of [`Derived::KEYS`]
    pub named: [Option<String>; 9],
    pub levels: Vec<String>,
    pub kappa: String,
}

impl Derived {
    pub const KEYS: [&str; 9] = [
        "noConfusion",
        "diag",
        "noConfusionFn",
        "Below",
        "below",
        "recBelow",
        "belows",
        "isSet",
        "discrete",
    ];

    fn json(self) -> Value {
        let mut row = json!({"data": self.data, "sort": self.sort, "ap": self.ap, "tails": self.tails, "levels": self.levels, "kappa": self.kappa});
        for (key, name) in Derived::KEYS.into_iter().zip(self.named) {
            row[key] = name.into();
        }
        row
    }

    pub fn of_json(row: &Value) -> Result<Derived, String> {
        let ap = |it: &Value| {
            let con = count32(&it[0], "ap constructor")?;
            Ok::<_, String>((con, string(&it[1])?))
        };
        let tail = |it: &Value| match it.as_array().map(Vec::as_slice) {
            Some([at, name]) => {
                let n = at.as_u64().ok_or("tail position")?;
                let pos =
                    usize::try_from(n).map_err(|_| format!("tail position out of range: {n}"))?;
                Ok((pos, string(name)?))
            }
            _ => Err("tail".to_string()),
        };
        let tails = |it: &Value| {
            let con = count32(&it[0], "tails constructor")?;
            let all = it[1].as_array().ok_or("tails")?.iter().map(tail);
            Ok::<_, String>((con, all.collect::<Result<_, _>>()?))
        };
        let mut named: [Option<String>; 9] = Default::default();
        for (name, key) in named.iter_mut().zip(Derived::KEYS) {
            *name = (!row[key].is_null())
                .then(|| string(&row[key]))
                .transpose()?;
        }
        Ok(Derived {
            data: string(&row["data"])?,
            sort: count32(&row["sort"], "sort")?,
            ap: list(row, "ap")?.iter().map(ap).collect::<Result<_, _>>()?,
            tails: (list(row, "tails")?.iter().map(tails)).collect::<Result<_, _>>()?,
            named,
            levels: (list(row, "levels")?.iter().map(string)).collect::<Result<_, _>>()?,
            kappa: string(&row["kappa"])?,
        })
    }
}

/// An interface object. A load reads it a row at a time ([`Object`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Interface {
    pub globals: Vec<(Declared, Global)>,
    pub exports: Vec<Export>,
    pub uses: Vec<Use>,
    pub modules: Vec<Module>,
    pub derived: Vec<Derived>,
    /// the spellings of rows that stand beside a child of that name
    pub beside_a_child: Vec<String>,
    /// by the spelling of a row that denotes a module: what its line passes
    pub taken_at: Vec<(String, String)>,
    /// how many level parameters the module takes
    pub takes: u32,
    pub blocks: Vec<Block>,
}

/// A named block: its path, how many level parameters it takes, and the spellings that it leaves out. Its rows are spelled with its path and a blank in front, `X.Y f`, and are `pub` here if `pub` rows lead to it.
pub type Block = (String, u32, Vec<String>);

impl Interface {
    pub fn of_json(v: &Value) -> Result<Interface, String> {
        fn all<T>(
            v: &Value,
            key: &str,
            of: fn(&Value) -> Result<T, String>,
        ) -> Result<Vec<T>, String> {
            list(v, key)?.iter().map(of).collect()
        }
        let taken_at = v[TAKEN_AT].as_object().into_iter().flatten();
        Ok(Interface {
            globals: all(v, "globals", |it| {
                Ok((Declared::of_json(it)?, Global::of_json(it)?))
            })?,
            exports: all(v, "exports", Export::of_json)?,
            uses: all(v, "uses", Use::of_json)?,
            modules: all(v, "modules", Module::of_json)?,
            derived: all(v, "derived", Derived::of_json)?,
            beside_a_child: Object(v).beside_a_child()?,
            taken_at: (taken_at.map(|(spelling, it)| Ok((spelling.clone(), string(it)?))))
                .collect::<Result<_, String>>()?,
            takes: Object(v).takes()?,
            blocks: Object(v).blocks()?,
        })
    }

    /// With the keys of each object sorted.
    pub fn json(self) -> Value {
        let module = |it: Module| json!([it.spelling, it.of, it.public]);
        let mut all = Map::from_iter(
            [
                (
                    "globals",
                    self.globals.into_iter().map(|(d, it)| it.json(d)).collect(),
                ),
                (
                    "exports",
                    self.exports.into_iter().map(Export::json).collect(),
                ),
                ("uses", self.uses.into_iter().map(Use::json).collect()),
                ("modules", self.modules.into_iter().map(module).collect()),
                (
                    "derived",
                    self.derived.into_iter().map(Derived::json).collect(),
                ),
            ]
            .map(|(key, list)| (key.to_string(), Value::Array(list))),
        );
        if !self.beside_a_child.is_empty() {
            all.insert(BESIDE_A_CHILD.into(), self.beside_a_child.into());
        }
        if !self.taken_at.is_empty() {
            all.insert(TAKEN_AT.into(), self.taken_at.into_iter().collect());
        }
        if self.takes > 0 {
            all.insert(TAKES.into(), self.takes.into());
        }
        if !self.blocks.is_empty() {
            all.insert(BLOCKS.into(), json!(self.blocks));
        }
        let mut all = Value::Object(all);
        all.sort_all_objects();
        all
    }
}

/// An interface object with its rows read, in a fraction of the memory of its JSON. What cannot be read holds why, for the load to say when it comes to it.
#[derive(Debug)]
#[allow(clippy::type_complexity)]
pub struct Rows {
    pub globals: Read<Vec<(Read<Declared>, Read<Global>)>>,
    pub derived: Read<Vec<Read<Derived>>>,
    /// `Err`: what [`Export::place_in`] gives, and the refusal
    pub exports: Read<Vec<Result<Export, (Read<usize>, String)>>>,
    /// `Err`: what [`Use::hidden_spelling`] gives, and the refusal
    pub uses: Read<Vec<Result<Use, (Read<Option<String>>, String)>>>,
    /// each with [`Object::taken_at`]
    pub modules: Read<Vec<Read<(Module, Read<Option<String>>)>>>,
    pub beside_a_child: Read<Vec<String>>,
    pub takes: Read<u32>,
    pub blocks: Read<Vec<Block>>,
    pub lines_named: Vec<String>,
    /// whether a row names another by its stable name
    pub names_rows: bool,
}

type Read<T> = Result<T, String>;

impl From<&Value> for Rows {
    fn from(v: &Value) -> Rows {
        fn all<T>(v: &Value, key: &str, of: impl Fn(&Value) -> T) -> Read<Vec<T>> {
            Ok(list(v, key)?.iter().map(of).collect())
        }
        let object = Object(v);
        let module = |it: &Value| {
            let row = Module::of_json(it)?;
            let at = object.taken_at(&row.spelling);
            Ok((row, at))
        };
        let lines_named = Vec::from_iter(object.lines_named().map(str::to_string));
        Rows {
            globals: all(v, "globals", |it| {
                (Declared::of_json(it), Global::of_json(it))
            }),
            derived: all(v, "derived", Derived::of_json),
            exports: all(v, "exports", |it| {
                Export::of_json(it).map_err(|why| (Export::place_in(it), why))
            }),
            uses: all(v, "uses", |it| {
                Use::of_json(it).map_err(|why| (Use::hidden_spelling(it), why))
            }),
            modules: all(v, "modules", module),
            beside_a_child: object.beside_a_child(),
            takes: object.takes(),
            blocks: object.blocks(),
            names_rows: any(&v["globals"]).any(|row| any(&row["set"]).next().is_some())
                || any(&v["uses"]).next().is_some()
                || !lines_named.is_empty(),
            lines_named,
        }
    }
}

/// An interface object that has been parsed as JSON.
#[derive(Clone, Copy)]
pub struct Object<'v>(pub &'v Value);

impl<'v> Object<'v> {
    /// The rows under `key`: globals, exports, uses, modules or derived.
    pub fn rows(self, key: &str) -> Result<&'v [Value], String> {
        list(self.0, key)
    }

    pub fn beside_a_child(self) -> Result<Vec<String>, String> {
        any(&self.0[BESIDE_A_CHILD]).map(string).collect()
    }

    pub fn taken_at(self, spelling: &str) -> Result<Option<String>, String> {
        passes(self.0[TAKEN_AT].get(spelling))
    }

    pub fn takes(self) -> Result<u32, String> {
        match self.0.get(TAKES) {
            None | Some(Value::Null) => Ok(0),
            Some(n) => count32(n, TAKES),
        }
    }

    /// Each after those to which it has rows.
    pub fn blocks(self) -> Result<Vec<Block>, String> {
        let block = |it: &Value| serde_json::from_value(it.clone()).map_err(|_| BLOCKS.to_string());
        any(&self.0[BLOCKS]).map(block).collect()
    }

    /// The rows, by their stable names, of the lines through which its names pass terms.
    pub fn lines_named(self) -> impl Iterator<Item = &'v str> {
        let of_modules = (self.0[TAKEN_AT].as_object().into_iter()).flat_map(|it| it.values());
        (any(&self.0["globals"]).flat_map(|row| any(&row["set-at"])))
            .chain(any(&self.0["uses"]).map(|row| &row["at"]))
            .chain(any(&self.0["exports"]).map(|row| &row["at"]))
            .chain(of_modules)
            .filter_map(Value::as_str)
            .flat_map(|text| text.lines().filter_map(|step| step.strip_prefix('=')))
    }

    /// The kernel's names for which it has a row or derived definitions: under each key of a row, and not only under the first, by which it is read.
    pub fn items_named(self) -> impl Iterator<Item = &'v str> {
        let of_a_row = |row: &'v Value| {
            (["def", "sealed", "fieldfn", "data", "record"].into_iter())
                .filter_map(move |key| row.get("kernel")?.get(key)?.as_str())
        };
        (any(&self.0["globals"]).flat_map(of_a_row))
            .chain(any(&self.0["derived"]).filter_map(|it| it.get("data")?.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `json` writes comes back as it went in.
    #[test]
    fn a_fixity_comes_back_from_its_row() {
        for fixity in [
            Fixity {
                assoc: Assoc::Non,
                level: 0,
            },
            Fixity {
                assoc: Assoc::Left,
                level: 6,
            },
            Fixity {
                assoc: Assoc::Right,
                level: u32::MAX,
            },
        ] {
            assert_eq!(Fixity::of_json(&fixity.json()), Ok(Some(fixity)));
        }
    }

    /// Only `null` is no fixity: a row of another shape is refused, not read as one that is absent.
    #[test]
    fn only_null_is_no_fixity() {
        assert_eq!(Fixity::of_json(&Value::Null), Ok(None));
        for malformed in [
            json!(["left"]),
            json!(["left", 6, 0]),
            json!("left"),
            json!(6),
            json!({"assoc": "left", "level": 6}),
        ] {
            assert!(
                Fixity::of_json(&malformed).is_err(),
                "{malformed} must be refused, not read as no fixity"
            );
        }
    }

    /// An associativity that is not one of the three, or a level that is no `u32`, is refused rather than
    /// silently becoming `non` or wrapping.
    #[test]
    fn a_fixity_of_an_unknown_associativity_or_a_bad_level_is_refused() {
        for malformed in [
            json!(["bogus", 0]),
            json!([null, 0]),
            json!(["non", -1]),
            json!(["left", 4_294_967_296u64]),
            json!(["right", "6"]),
        ] {
            assert!(Fixity::of_json(&malformed).is_err(), "{malformed}");
        }
    }

    #[test]
    fn items_named_names_a_sealed_row() {
        let object = json!({
            "globals": [{"kernel": {"sealed": "M.f"}}, {"kernel": {"def": "M.g"}}],
            "derived": []
        });
        let named: Vec<_> = Object(&object).items_named().collect();
        assert_eq!(named, ["M.f", "M.g"]);
    }
}
