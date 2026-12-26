// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
//! `publish_site FOLDER ENDPOINT REGION BUCKET ROOTS [PREFIX]`: sends the files of FOLDER that changed to the
//! bucket, over https to a server that one of the certificates in the PEM file ROOTS vouches for. The keys are read
//! from `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`, never from the command line, which other users can see.

use object_store::{Config, Credentials, Date, Store};
use publish_site::{publish, Bucket};
use std::error::Error;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use x509::trust::RootsError;

fn now() -> Date {
    // A clock before 1970 gives a date that the store refuses.
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (day, rest) = (datetime::calendar::Date::from_days((seconds / 86400) as i64), (seconds % 86400) as u32);
    Date { year: day.year(), month: day.month(), day: day.day(), hour: rest / 3600, minute: rest / 60 % 60, second: rest % 60 }
}

fn run(args: &[String]) -> Result<(), Box<dyn Error>> {
    let (folder, endpoint, region, bucket, roots, prefix) = match args {
        [folder, endpoint, region, bucket, roots] => (folder, endpoint, region, bucket, roots, ""),
        [folder, endpoint, region, bucket, roots, prefix] => (folder, endpoint, region, bucket, roots, prefix.as_str()),
        _ => return Err("usage: publish_site FOLDER ENDPOINT REGION BUCKET ROOTS [PREFIX]".into()),
    };
    let key = |name: &str| std::env::var(name).map_err(|_| format!("{name} is not set"));
    let credentials = Credentials::new(&key("AWS_ACCESS_KEY_ID")?, &key("AWS_SECRET_ACCESS_KEY")?);
    let text = std::fs::read_to_string(roots).map_err(|e| format!("cannot read {roots}: {e}"))?;
    let mut trusted = client::Roots::new();
    let (mut added, mut last) = (0, None);
    for certificate in tls::pem::certificates(&text)? {
        // A system's own list has old certificates that `x509` is too strict for. Without them fewer servers are
        // trusted, never more.
        match trusted.add_der(&certificate) {
            Err(e @ RootsError::TooMany) => return Err(e.into()),
            Err(e) => last = Some(e),
            Ok(()) => added += 1,
        }
    }
    if let (0, Some(e)) = (added, last) {
        return Err(e.into());
    }
    let config = Config {
        endpoint: endpoint.clone(),
        region: region.clone(),
        bucket: bucket.clone(),
        credentials,
        service: "s3".to_string(),
    };
    let report = publish(Path::new(folder), prefix, &Bucket { store: Store::new(config, Arc::new(trusted)), now })?;
    for key in &report.sent {
        println!("sent {key}");
    }
    for name in &report.left_out {
        println!("left out {name}");
    }
    println!("{} sent, {} unchanged, {} left out", report.sent.len(), report.unchanged, report.left_out.len());
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("publish_site: {e}");
        std::process::exit(1);
    }
}
