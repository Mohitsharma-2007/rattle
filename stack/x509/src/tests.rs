//! The tests. The claims of each module's doc are tested here, by the name of
//! the claim, in a file for each module. `controls.py` plants one bug at a time
//! and names the test that must fail.

use crate::der::Reader;
use crate::error::Error;
use crate::testing::*;
use crate::Certificate;

fn read_one(bytes: &[u8]) -> Result<crate::der::Tlv<'_>, Error> {
    Reader::new(bytes).read()
}

fn parse_err(parts: &Parts) -> Error {
    Certificate::parse(&parts.build()).unwrap_err()
}

fn with_exts(exts: Vec<Vec<u8>>) -> Parts {
    let mut p = Parts::new();
    p.exts = Some(exts);
    p
}

mod algorithm;
mod certificate;
mod client;
mod der;
mod extensions;
mod constraints;
mod hostname;
mod limbo;
mod name;
mod recorded;
mod robust;
mod time;
mod trust;
mod verify;
mod verify_paths;
mod verify_recorded;
