// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! A program with code that only the server has. `ui`'s tests build it as a
//! client and, with `--cfg rpc_server`, as a server.

ui::server_only! {
    use std::collections::BTreeMap;

    /// The shop's margin, in percent.
    pub const MARGIN: u32 = 25;

    pub fn price_with_margin(item: &str) -> Option<u32> {
        let costs = BTreeMap::from([("pear", 200), ("server-only-item-52d8c3", 9)]);
        costs.get(item).map(|cost| cost + cost * MARGIN / 100)
    }
}

pub fn first_price(item: &str) -> Option<u32> {
    let _ = item;
    ui::on_server! {
        eprintln!("server-only-log-81fe06");
        price_with_margin(item).unwrap_or(0)
    }
}

pub fn main() {
    println!("shared-label {:?}", first_price("pear"));
}
