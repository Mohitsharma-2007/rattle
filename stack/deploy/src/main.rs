// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
//! `deploy HOST NAME IMAGE`: writes the deploy file for HOST (`fly`,
//! `cloud-run`, `ecs`, `container-instances`, `kubernetes` or `google-setup`) to
//! standard output.

use deploy::{cloud_run, container_instances, ecs, fly, google_setup, kubernetes, App};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [host, name, image] = args.as_slice() else {
        eprintln!("usage: deploy fly|cloud-run|ecs|container-instances|kubernetes|google-setup NAME IMAGE");
        std::process::exit(2);
    };
    let app = match App::new(name, image) {
        Ok(app) => app,
        Err(e) => {
            eprintln!("deploy: {e:?}");
            std::process::exit(2);
        }
    };
    let text = match host.as_str() {
        "fly" => fly::fly_toml(&app),
        "cloud-run" => cloud_run::service_yaml(&app),
        // The defaults are within what these two give.
        "ecs" => ecs::template_yaml(&app).expect("the default app fits"),
        "container-instances" => container_instances::instance_json(&app).expect("the default app fits"),
        "kubernetes" => kubernetes::manifest_yaml(&app),
        // Its names are shorter than an app's may be.
        "google-setup" => match google_setup::main_tf(&app) {
            Ok(text) => text,
            Err(e) => {
                eprintln!("deploy: {e:?}");
                std::process::exit(2);
            }
        },
        _ => {
            eprintln!("deploy: unknown host {host}");
            std::process::exit(2);
        }
    };
    print!("{text}");
}
