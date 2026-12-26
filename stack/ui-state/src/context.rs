//! Values a component makes available to its descendants by type.
//! A child inherits its parent's bindings. A nearer provider hides only
//! the binding of the same type, and only in that subtree.
//!
//! Every scope made from one `Context::new()` also shares that app's root
//! values. Any scope can provide one, however deep, and `find` reads it from
//! any other: the root itself, a sibling or a scope made earlier. Another
//! `Context::new()` is another app and shares nothing.

use std::any::{Any, TypeId, type_name};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

/// No ancestor provided the requested type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Missing(pub &'static str);

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "no context provider for {}", self.0)
    }
}

impl std::error::Error for Missing {}

type Values = BTreeMap<TypeId, Rc<dyn Any>>;

/// An immutable scope. Cloning a scope shares its table. Adding a provider
/// copies the table of handles, so the values themselves need not be Clone.
/// Only the root values, shared by every scope of the app, can change.
#[derive(Clone, Default)]
pub struct Context {
    values: Rc<Values>,
    root: Rc<RefCell<Values>>,
}

impl Context {
    pub fn new() -> Self {
        Self::default()
    }

    /// Use the returned scope when building the provider's subtree.
    #[must_use]
    pub fn provide<T: Any>(&self, value: T) -> Self {
        let mut values = (*self.values).clone();
        values.insert(TypeId::of::<T>(), Rc::new(value));
        Self {
            values: Rc::new(values),
            root: Rc::clone(&self.root),
        }
    }

    fn missing<T: Any>() -> Missing {
        Missing(type_name::<T>())
    }

    /// Provide a value at the app root, for every scope of this app to
    /// [`find`](Self::find), and get a handle to it. A later value of the
    /// same type replaces it; handles already taken keep the old one.
    ///
    /// This wakes no one: a component that looked before the value arrived
    /// sees it on its next run. Provide a signal for a value that changes.
    /// A root value lives as long as any scope of its app, so one that holds
    /// a `Context` of the same app keeps both alive until it is replaced.
    pub fn provide_root<T: Any>(&self, value: T) -> Rc<T> {
        let value = Rc::new(value);
        let replaced = self.root.borrow_mut().insert(TypeId::of::<T>(), value.clone());
        // The table is no longer borrowed, so the old value's own `Drop`
        // may use this context.
        drop(replaced);
        value
    }

    /// The nearest ancestor's value of exactly this type, or else the one at
    /// the app root. The handle borrows nothing, so it can be kept while
    /// other root values are provided.
    pub fn find<T: Any>(&self) -> Result<Rc<T>, Missing> {
        let kind = TypeId::of::<T>();
        let value = match self.values.get(&kind) {
            Some(value) => Some(Rc::clone(value)),
            None => self.root.borrow().get(&kind).cloned(),
        };
        value
            .and_then(|value| value.downcast::<T>().ok())
            .ok_or_else(Self::missing::<T>)
    }

    /// Borrow the nearest value of exactly this type. For a signal, read
    /// the returned handle through the memo or effect's tracking context.
    /// Only ancestors are searched; [`find`](Self::find) tries the app root
    /// too.
    pub fn get<T: Any>(&self) -> Result<&T, Missing> {
        self.values
            .get(&TypeId::of::<T>())
            .and_then(|value| value.downcast_ref::<T>())
            .ok_or_else(Self::missing::<T>)
    }
}
