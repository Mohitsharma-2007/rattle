// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0

//! A crate's inputs, and every result computed from them.

ghost { from Rattle.driver.specs.Inputs use MayAsk };
ghost { from Rattle.driver.specs.Internal.Session use HasInputs };
ghost { from Rattle.driver.specs.Keys use CanHold };
ghost { from Rattle.driver.specs.Ranks use StartsAtAnItem };
ghost { from Rattle.engine.specs.Table use HasKey };
ghost { from RattleLemmas.Options use IfSome };
ghost { from RattleLemmas.Quantifiers use All };
ghost { from RattleLemmas.Results use IfErr, OnOk };

use crate::back::foreign::ForeignHeaders;
use crate::back::lasting::Lasting;
use crate::back::pieces::{Prepared, callees_of};
use crate::batch::{Batch, Batches};
use crate::callees::Callees;
use crate::codegen_interface::Exported;
use crate::imports::{Imported, Loaded};
use crate::modules::{Asked, Module};
use crate::passes::Claims;
use crate::passes::markers::Markers;
use crate::query::{Building, Key, Passes, Value};
use crate::scope::are_shared;
use crate::scope::reals::Reals;
use crate::scratch::Scratches;
use crate::testing::Tests;
use base::{ItemId, KeyFilter, Name};
use codegen::{Declarations, Header, Neighbors, Unit};
use engine::{Cycle, Engine, Mode};
use expansion::Configuration;
use limits::{CompilationConfig, EffortConfig, QUICK_QUERIES_PER_THREAD};
use mir_library::Layouts;
use pool::Pool;
use resolve::Interface;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Drop)]
pub struct Session {
    pub(crate) name: Name,
    pub(crate) modules: Vec<Module>,
    pub(crate) has_every_file: bool,
    pub(crate) has_news: bool,
    pub(crate) asked_modules: Asked,
    pub(crate) dependencies: Vec<Interface>,
    pub(crate) imported: Imported,
    pub(crate) given: Given,
    /// See [`Session::start_from`].
    pub(crate) loaded: Option<Loaded>,
    pub(crate) configuration: Configuration,
    pub(crate) may_be_library: bool,

    /// The modules edited since the crate last resolved, or `None` if all of it has to resolve again.
    pub(crate) edited: Option<Vec<ItemId>>,
    pub(crate) batches: Batches,
    pub(crate) callees: Callees,
    pub(crate) prepared: Prepared,
    /// The last codegen interface.
    pub(crate) exported: Option<Exported>,
    /// The crate's own, as it was last asked for.
    pub(crate) interface: Option<Interface>,
    pub(crate) is_interface_stale: bool,
    pub(crate) interface_has_names: bool,
    pub(crate) lasting: Box<Lasting>,
    /// What the last object imports, sorted.
    pub(crate) last_imports: Vec<ItemId>,
    /// The types that generic futures held, when those were last checked for holding themselves.
    pub(crate) in_frames: HashSet<ItemId>,
    /// Whether the last update left all outputs as they are.
    pub(crate) are_outputs_kept: bool,
    /// Whether the dependencies have changed since the crate last resolved.
    pub(crate) are_imports_new: bool,
    /// Whether no item has a built-in item's id, as far as that has been tested since the last update.
    pub(crate) are_built_ins_free: bool,
    /// The keys that have been asked of the indexes of impls.
    pub(crate) asked: KeyFilter,

    pub(crate) passes: Passes,
    pub(crate) claims: Claims,
    pub(crate) markers: Markers,
    pub(crate) reals: Reals,
    pub(crate) engine: Engine<Passes>,
    ghost has_inputs: { HasInputs engine.inputs batches passes.batch_of },
}

/// See [`Session::join_build`].
#[derive(Drop)]
pub(crate) struct Given {
    pub(crate) omits_unused_impls: bool,
    pub(crate) interfaces: Vec<Interface>,
    pub(crate) layouts: Imported,
    /// See [`Session::share_object_with`].
    pub(crate) partners: HashSet<ItemId>,
}

impl Session {
    /// It has no source until [`Self::load`].
    pub fn new(
        mode: Mode,
        name: &str,
        limits: CompilationConfig,
        effort: EffortConfig,
        dependencies: Vec<Interface>,
        codegen_interfaces: &[Arc<Unit>],
    ) -> Self {
        Session::with_tests(
            Tests::Erased,
            mode,
            name,
            limits,
            effort,
            dependencies,
            codegen_interfaces,
        )
    }

    pub fn with_tests(
        tests: Tests,
        mode: Mode,
        name: &str,
        limits: CompilationConfig,
        effort: EffortConfig,
        dependencies: Vec<Interface>,
        codegen_interfaces: &[Arc<Unit>],
    ) -> Self {
        let imported = Imported::new(&made(codegen_interfaces));
        let mut engine = Engine::new(mode);
        engine.set(Key::Imported, Value::Imported(()));
        engine.set(Key::Generators, Value::Ids(Vec::new()));
        let batches = Batches::new();
        let passes = Passes::new(mode, name, limits, effort);

        Session {
            name: Name::new(name),
            modules: Vec::new(),
            has_every_file: true,
            has_news: false,
            asked_modules: HashMap::new(),
            dependencies,
            imported,
            given: Given {
                omits_unused_impls: false,
                interfaces: Vec::new(),
                layouts: Imported::new(&[]),
                partners: HashSet::new(),
            },
            loaded: None,
            configuration: Configuration::without_features(tests),
            may_be_library: true,
            edited: None,
            batches,
            callees: Callees::new(),
            prepared: Prepared::empty(limits),
            exported: None,
            interface: None,
            is_interface_stale: false,
            interface_has_names: false,
            are_built_ins_free: false,
            lasting: Box::new(Lasting::none()),
            passes,
            claims: Claims::new(),
            markers: Markers::new(),
            reals: Reals::new(),
            engine,
            last_imports: Vec::new(),
            in_frames: HashSet::new(),
            are_outputs_kept: false,
            are_imports_new: false,
            asked: KeyFilter::none(),
        }
    }

    /// The buffers that another crate's passes have grown serve this one too.
    pub fn share_scratches(&mut self, scratches: Scratches) {
        self.passes.scratches = scratches;
    }

    /// A build calls this, before it asks for any output. Only the library can declare intrinsics,
    /// system calls and lang items.
    pub fn set_may_be_library(&mut self, may_be_library: bool) {
        self.may_be_library = may_be_library;
    }

    pub fn set_interfaces(&mut self, dependencies: Vec<Interface>) {
        if !are_shared(&dependencies, &self.dependencies) {
            self.dependencies = dependencies;
            self.are_imports_new = true;
        }
    }

    pub fn set_codegen_interfaces(&mut self, interfaces: &[Arc<Unit>]) {
        self.set_layouts(&made(interfaces));
    }

    /// The same, for interfaces of which some may still be packed.
    pub fn set_layouts(&mut self, interfaces: &[Layouts]) {
        if !self.imported.is_shared_with(interfaces) {
            self.imported = Imported::new(interfaces);
            self.keep_loaded();
            self.are_imports_new = true;
        }
    }

    /// Whether these are the interfaces of its dependency at this position.
    pub fn has_dependency(&self, position: usize, types: &Interface, layouts: &Layouts) -> bool {
        matches!(self.dependencies.get(position), Some(it) if it.is_shared_with(types))
            && matches!(self.layouts().get(position), Some(it) if it.is_shared_with(layouts))
    }

    /// No edit in place reaches what crates share, so if that is gone, all of the crate resolves again.
    fn keep_loaded(&mut self) {
        let Some(loaded) = &self.loaded else {
            return;
        };
        if loaded.rest_of(self.imported.interfaces()).is_some() {
            self.imported.use_loaded(loaded);
        } else {
            self.loaded = None;
            self.edited = None;
        }
    }

    pub fn layouts(&self) -> &[Layouts] {
        self.imported.interfaces()
    }

    /// Those of both files of `core` and of `std`, or of all that `std` is made from, as far as they
    /// were read.
    pub fn library_checksums(&self) -> Vec<(&str, u64)> {
        let mut all = Vec::new();
        for (types, layouts) in self.dependencies.iter().zip(self.layouts()) {
            if (types.is_core() || types.is_std() || self.name.as_str() == "std")
                && let (Some(first), Some(second)) = (types.checksum(), layouts.checksum())
            {
                all.push((types.krate(), first));
                all.push((types.krate(), second));
            }
        }
        all
    }

    /// The crate's interface then copies nothing from `core` or `std`. So each dependent has to be given
    /// the same file for `core`, and for `std` if the interface mentions it. Call this before asking for
    /// any output.
    pub fn omit_library(&mut self) {
        let mut given = self.dependencies.clone();
        given.retain(|it| it.is_core() || it.is_std());
        self.given.interfaces = given;
    }

    /// The crate's object then imports only the impls that it names, so the caller has to notice a
    /// change to any other. Call this before asking for it.
    pub fn omit_unused_impls(&mut self) {
        self.given.omits_unused_impls = true;
    }

    /// For a crate whose outputs are used only by this process. Each of its dependents has these
    /// interfaces too, so the crate's own won't copy from them. Call this whenever they change.
    pub fn join_build(&mut self, interfaces: Vec<Interface>, codegen_interfaces: &[Layouts]) {
        self.is_interface_stale |= !still_give(
            &self.given.interfaces,
            &interfaces,
            &self.dependencies,
        );
        if let Some(exported) = &mut self.exported
            && !self
                .given
                .layouts
                .has_ids_among(codegen_interfaces, &self.imported)
        {
            exported.note_loss();
        }

        let mut layouts = Imported::new(codegen_interfaces);
        if let Some(loaded) = &self.loaded {
            layouts.use_loaded(loaded);
        }
        self.given = Given {
            omits_unused_impls: true,
            interfaces,
            layouts,
            partners: HashSet::new(),
        };
    }

    /// After that, for crates whose objects the caller joins with this one's. It imports nothing of
    /// theirs but linked items.
    pub fn share_object_with(&mut self, partners: &[&str]) {
        for name in partners {
            self.given.partners.insert(ItemId::root(name));
        }
    }

    /// Saves loading these again, if its dependencies start with them. It changes no output. Call this
    /// after setting the interfaces.
    pub fn start_from(&mut self, loaded: &Loaded) {
        if matches!(&self.loaded, Some(old) if old.is_shared_with(loaded)) {
            return;
        }
        self.edited = None;
        self.imported.use_loaded(loaded);
        self.given.layouts.use_loaded(loaded);
        self.loaded = Some(loaded.clone());
        self.are_imports_new = true;
    }

    pub fn modules(&self) -> &[Module] {
        &self.modules
    }

    /// Whether it is resolved, and has too little code to share among threads.
    pub fn is_small(&self) -> bool {
        let mut bytes = 0usize;
        for module in &self.modules {
            bytes = bytes.saturating_add(module.source().as_str().len());
        }
        !self.is_edited()
            && bytes < limits::MIN_SHARED_SOURCE_BYTES
            && self.items().added().len() < limits::MIN_SHARED_ITEMS
    }

    /// Whether its files or its dependencies' interfaces have changed since it last resolved.
    pub fn is_edited(&self) -> bool {
        !self
            .edited
            .as_ref()
            .is_some_and(|modules| modules.is_empty())
            || !self.passes.scope.has_dependencies(&self.dependencies)
            || !self
                .passes
                .scope
                .computing
                .imported
                .is_shared(&self.imported)
    }

    /// For when more than bodies have changed.
    pub(crate) fn forget_outputs(&mut self)
        ensures { self.new.engine ≡ self.old.engine }
    {
        self.lasting = Box::new(Lasting::none());
    }

    /// The queries that have run since the last edit.
    pub fn executed(&self) -> &[Key] {
        if self.is_edited() {
            return &[];
        }
        self.engine.executed()
    }

    /// Has each query that read the dependencies run again, if they are new.
    pub(crate) fn note_new_imports(&mut self) {
        if std::mem::replace(&mut self.are_imports_new, false) {
            self.set_imported();
        }
    }

    fn set_imported(&mut self) {
        self.engine.set(Key::Imported, Value::Imported(()));
    }

    pub(crate) fn try_build(&mut self, keys: &[Key], pool: &Pool) -> Result<(), Cycle<Key>>
        requires { All (MayAsk self.old.engine.inputs) keys.now }
        ensures inputs { self.new.engine.inputs ≡ self.old.engine.inputs }
        ensures built { OnOk result (All (HasKey self.new.engine.results) keys.now) }
        ensures cycle { IfErr result StartsAtAnItem }
    {
        self.try_build_with(&ForeignHeaders::none(), keys, pool)
    }

    pub(crate) fn try_build_with(
        &mut self,
        foreign: &ForeignHeaders,
        keys: &[Key],
        pool: &Pool,
    ) -> Result<(), Cycle<Key>>
        requires { All (MayAsk self.old.engine.inputs) keys.now }
        ensures inputs { self.new.engine.inputs ≡ self.old.engine.inputs }
        ensures built { OnOk result (All (HasKey self.new.engine.results) keys.now) }
        ensures cycle { IfErr result StartsAtAnItem }
    {
        let alone = pool.alone();
        let is_edit = matches!(self.passes.mode, Mode::Incremental);
        let pool = if is_edit && are_quick(keys) {
            &alone
        } else {
            pool
        };
        let batches = self.to_lower(keys);
        let building = Building::new(&self.passes, foreign, batches, pool);
        let outcome = engine::build(&mut self.engine, &building, keys, pool);
        building.tested.leave_marks();
        outcome
    }

    /// Builds MIR, and then lowers the headers that it calls, while their items are still marked.
    pub(crate) fn try_build_callers(
        &mut self,
        keys: &[Key],
        pool: &Pool,
    ) -> Result<ForeignHeaders, Cycle<Key>>
        requires { All (MayAsk self.old.engine.inputs) keys.now }
        ensures inputs { self.new.engine.inputs ≡ self.old.engine.inputs }
        ensures cycle { IfErr result StartsAtAnItem }
    {
        let (none, batches) = (ForeignHeaders::none(), self.to_lower(keys));
        let building = Building::new(&self.passes, &none, batches, pool);
        if let Err(cycle) = engine::build(&mut self.engine, &building, keys, pool) {
            return Err(cycle);
        }
        let callees = callees_in(&self.engine, keys);
        let foreign = ForeignHeaders::new(
            &self.passes,
            &building.tested,
            &self.imported,
            callees,
            pool,
        );
        building.tested.leave_marks();
        Ok(foreign)
    }

    /// The batches whose MIR a one-shot build of these keys has to make. In any other, only the engine
    /// knows which it can reuse.
    fn to_lower(&self, keys: &[Key]) -> Vec<Arc<Batch>> {
        let mut batches = Vec::new();
        if matches!(self.passes.mode, Mode::Incremental) {
            return batches;
        }
        for key in keys {
            if let Key::Mir(id) = *key
                && self.find(*key).is_none()
                && let Some(Value::Text(text)) = self.find(Key::Text(id))
            {
                batches.push(text.batch.clone());
            }
        }
        batches
    }

    #[total]
    pub(crate) fn find(&self, key: Key) -> Option<&Value>
        ensures { IfSome result (λ value. CanHold key value.now) }
    {
        self.engine.get(key)
    }

    /// An edit may have made it wrong.
    pub(crate) fn last_value(&self, key: Key) -> Option<&Value>
        ensures { IfSome result (λ value. CanHold key value.now) }
    {
        self.engine.last_value(key)
    }

    pub(crate) fn get(&self, key: Key) -> &Value
        requires { HasKey self.now.engine.results key }
        ensures { CanHold key result.now }
    {
        self.engine.get(key).unwrap()
    }
}

impl Neighbors for Session {
    fn declarations(&self) -> &Declarations {
        &self.prepared.declarations
    }

    fn callees(&self, unit: &Unit) -> &[ItemId] {
        match callees_of(self, unit) {
            Some(callees) => callees,
            None => &[],
        }
    }

    fn header(&self, id: ItemId) -> Option<&Header> {
        match self.callees.header(id) {
            Some(header) => Some(header),
            None => self.find(Key::Header(id))?.header(),
        }
    }
}

/// Whether each has all that it had, but what is gone from all the dependencies. What one gains only
/// leaves a spare copy in the crate's interface.
fn still_give(old: &[Interface], new: &[Interface], all: &[Interface]) -> bool {
    old.len() == new.len()
        && old.iter().zip(new.iter()).all(|(a, b)| {
            a.is_shared_with(b) || (a.checksum() == b.checksum() && keeps_ids(a, b, all))
        })
}

fn keeps_ids(old: &Interface, new: &Interface, all: &[Interface]) -> bool {
    let mut rest = new.ids();
    for id in old.ids() {
        while let [first, others @ ..] = rest
            && first < id
        {
            rest = others;
        }
        if rest.first() != Some(id) && all.iter().any(|it| it.ids().binary_search(id).is_ok()) {
            return false;
        }
    }
    true
}

/// Whether building them takes less time than waking another thread.
fn are_quick(keys: &[Key]) -> bool {
    keys.len() <= QUICK_QUERIES_PER_THREAD
        && keys.iter().all(
            |key| !matches!(key, Key::Mir(_) | Key::Code(_) | Key::Owners | Key::MadeUp),
        )
}

fn callees_in(engine: &Engine<Passes>, keys: &[Key]) -> Vec<ItemId> {
    let mut ids = Vec::new();
    for key in keys {
        if let Some(Value::Mir(checked)) = engine.get(*key) {
            ids.extend_from_slice(&checked.callees);
        }
    }
    ids
}

fn made(units: &[Arc<Unit>]) -> Vec<Layouts> {
    units.iter().map(|it| Layouts::Made(it.clone())).collect()
}
