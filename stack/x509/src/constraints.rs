//! Name constraints (RFC 5280 section 4.2.1.10) for the names of one certificate.
//!
//! A CA that has the extension limits the names of the certificates below it in the path: the
//! server's own, and those intermediates that are not self-issued. Only two kinds of name are
//! applied, host names (`dNSName`) and addresses (`iPAddress`), and only in the `subjectAltName`
//! of the certificate: no common name, no subject. The rules, each with its test:
//!
//! - A name of a kind that has a permitted subtree has to be in one of them, and a name in an
//!   excluded subtree is refused, and the excluded subtree wins
//!   (`a_name_has_to_be_in_a_permitted_subtree_and_not_in_an_excluded_one`).
//! - A kind with no subtree limits nothing, and neither does a certificate that has no name of the kind
//!   (`a_kind_with_no_subtree_limits_nothing`).
//! - A host name constraint `example.com` holds for `example.com` and for every name below it; `.example.com`
//!   for every name below it and not for `example.com`; the empty one for every name. Case does not
//!   matter, and labels are whole (`a_host_name_constraint_holds_for_the_name_and_those_below_it`).
//! - A wildcard name `*.example.com` is taken for the names it stands for, `label.example.com` for every label: it is
//!   refused if one of them is excluded, or if all of them are not inside a permitted subtree (so a CA that may issue
//!   for `x.example.com` only cannot issue `*.example.com`) (`a_wildcard_is_checked_for_what_it_stands_for`).
//! - An address constraint is an address and a mask of the same length, 4 or 16 bytes each; an address of the
//!   other length is not in it (`an_address_is_in_a_subtree_if_the_masked_bytes_are_equal`).
//! - A constraint of another kind (an e-mail name, a URI, a directory name, an other name, a registered
//!   identifier) in a critical extension is `UnsupportedConstraint` whatever the names are; in a
//!   non-critical one it is left out (`a_critical_constraint_of_another_kind_is_not_trusted`).
//! - At most 250,000 comparisons of a name with a subtree for one call, and then `TooMuchWork`
//!   (`the_comparisons_have_a_budget`). A name and a subtree of two kinds count as well
//!   (`a_name_and_a_subtree_of_two_kinds_are_a_comparison`).
//!
//! The names and the constraints are public data. The code is plain and makes no constant-time claim.

use crate::extensions::NameConstraints;
use crate::name::GeneralName;
use crate::verify::{VerifyError, MAX_NAME_COMPARISONS};
use crate::Certificate;

/// Checks the names of `cert` against `nc`, and counts the comparisons in `used`.
pub(crate) fn apply(nc: &NameConstraints<'_>, critical: bool, cert: &Certificate<'_>, used: &mut usize) -> Result<(), VerifyError> {
    let supported = |g: &GeneralName<'_>| matches!(g, GeneralName::DnsName(_) | GeneralName::IpAddress(_));
    if critical && !nc.permitted.iter().chain(&nc.excluded).all(supported) {
        return Err(VerifyError::UnsupportedConstraint);
    }
    let permits_dns = nc.permitted.iter().any(|g| matches!(g, GeneralName::DnsName(_)));
    let permits_ip = nc.permitted.iter().any(|g| matches!(g, GeneralName::IpAddress(_)));
    for name in cert.extensions.subject_alt_name.iter().flatten().filter(|n| supported(n)) {
        for excluded in &nc.excluded {
            spend(used)?;
            if within(name, excluded, true) {
                return Err(VerifyError::ConstraintViolated);
            }
        }
        let limited = if matches!(name, GeneralName::DnsName(_)) { permits_dns } else { permits_ip };
        if !limited {
            continue;
        }
        let mut found = false;
        for permitted in &nc.permitted {
            spend(used)?;
            if within(name, permitted, false) {
                found = true;
                break;
            }
        }
        if !found {
            return Err(VerifyError::ConstraintViolated);
        }
    }
    Ok(())
}

fn spend(used: &mut usize) -> Result<(), VerifyError> {
    *used += 1;
    if *used > MAX_NAME_COMPARISONS {
        return Err(VerifyError::TooMuchWork);
    }
    Ok(())
}

/// Whether `name` is in the subtree `constraint`. For a wildcard name, whether one of the names
/// that it stands for is (`any`), or all of them are (not `any`, for a permitted subtree).
/// A name is in no subtree of another kind.
fn within(name: &GeneralName<'_>, constraint: &GeneralName<'_>, any: bool) -> bool {
    match (name, constraint) {
        (GeneralName::DnsName(n), GeneralName::DnsName(c)) => dns_within(n, c, any),
        (GeneralName::IpAddress(n), GeneralName::IpAddress(c)) => ip_within(n, c),
        _ => false,
    }
}

fn ends_with_ignoring_case(name: &[u8], suffix: &[u8]) -> bool {
    name.len() >= suffix.len() && name[name.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
}

/// A plain (no wildcard) host name against a host name constraint.
fn plain_within(name: &[u8], constraint: &[u8]) -> bool {
    if constraint.is_empty() {
        return true;
    }
    if constraint[0] == b'.' {
        return name.len() > constraint.len() && ends_with_ignoring_case(name, constraint);
    }
    name.eq_ignore_ascii_case(constraint) || (name.len() > constraint.len() && name[name.len() - constraint.len() - 1] == b'.' && ends_with_ignoring_case(name, constraint))
}

fn dns_within(name: &[u8], constraint: &[u8], any: bool) -> bool {
    let Some(rest) = name.strip_prefix(b"*.") else {
        return plain_within(name, constraint);
    };
    // The names that `*.rest` stand for are `label.rest`, for every label. All of them are in the
    // subtree `c` (the constraint without its leading dot) if `rest` is `c` or ends with `.c`: then each
    // `label.rest` is below `c`, whatever the label is. A subtree that is one name below `rest`
    // (`x.rest`) holds for that label only, so it does not hold for all of them. The empty subtree holds for all.
    // A leading dot means "below" (`plain_within`): `label.rest` is never below a subtree that is one
    // label below `rest`, so that last branch is for a constraint without the dot.
    let (c, leading_dot) = match constraint.strip_prefix(b".") {
        Some(c) => (c, true),
        None => (constraint, false),
    };
    let all = constraint.is_empty()
        || rest.eq_ignore_ascii_case(c)
        || (rest.len() > c.len() && rest[rest.len() - c.len() - 1] == b'.' && ends_with_ignoring_case(rest, c));
    if !any {
        return all;
    }
    if all {
        return true;
    }
    // One of them is in the subtree if the subtree is one label below `rest` (`a.rest`).
    !leading_dot
        && c.len() > rest.len()
        && c[c.len() - rest.len() - 1] == b'.'
        && ends_with_ignoring_case(c, rest)
        && !c[..c.len() - rest.len() - 1].contains(&b'.')
}

/// `constraint` is an address and a mask, as long as two addresses.
fn ip_within(name: &[u8], constraint: &[u8]) -> bool {
    if constraint.len() != name.len() * 2 {
        return false;
    }
    let (address, mask) = constraint.split_at(name.len());
    name.iter().zip(address).zip(mask).all(|((n, a), m)| n & m == a & m)
}
