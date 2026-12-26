//! Code that only the server has.
//!
//! `server_only!` marks items, and `on_server!` a piece of a function that
//! the client also runs. Both stay in a build with `--cfg rpc_server`, the
//! switch that `rpc`'s server functions use, and in a crate's own tests.
//! Any other build is a client: the compiler never sees the marked code
//! there, so its strings and constants can't end up in the program. The
//! switch is not `target_arch`, since a desktop app is a client too, and a
//! server can be a Wasm module.

/// Marks items (functions, constants, imports, types) that only the server
/// has.
///
/// ```ignore
/// ui::server_only! {
///     use std::fs;
///
///     fn prices() -> String {
///         fs::read_to_string("/srv/prices.txt").unwrap_or_default()
///     }
/// }
/// ```
///
/// A client that names one of them does not compile. Shared code calls them
/// inside [`on_server!`](crate::on_server).
#[macro_export]
macro_rules! server_only {
    ($($item:item)*) => {
        $(
            #[cfg(any(rpc_server, test))]
            $item
        )*
    };
}

/// `Some` of the value of the code in it on the server, and `None` on a
/// client, which does not hold that code.
///
/// ```ignore
/// let first: Option<String> = ui::on_server!(prices());
/// ```
///
/// A variable that only this code uses is unused on a client; `let _ = name;`
/// before it keeps the compiler quiet.
#[macro_export]
macro_rules! on_server {
    ($($code:tt)*) => {{
        #[cfg(any(rpc_server, test))]
        { ::core::option::Option::Some({ $($code)* }) }
        #[cfg(not(any(rpc_server, test)))]
        { ::core::option::Option::None }
    }};
}
