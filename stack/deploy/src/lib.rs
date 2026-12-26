// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
//! `deploy`: deploy files for common container hosts, written from one
//! description of the app. See issue #286.
//!
//! Owns: `App`, its checks (`app`), and the writers: Fly.io's
//! `fly.toml` (`fly`), a Cloud Run service (`cloud_run`), an Amazon ECS
//! template (`ecs`), an Oracle Cloud container instance
//! (`container_instances`), a Kubernetes Deployment with its Service
//! (`kubernetes`), and a whole setup on Google Cloud with a database and a
//! bucket (`google_setup`). Never absorbs: building or pushing the image (`cloud/Containerfile`), calling a host's API, or
//! secrets (the host keeps them; a file here never holds one).
//!
//! The properties it keeps, tested in `tests.rs`: each file names the
//! app's image, port and health path, and runs it as a non-root user on a
//! read-only root where the host allows it; a name, image or path that
//! could break out of its place in the file is refused before anything is
//! written, and every one that is let through is written as a quoted
//! string, so YAML never reads `true`, `null` or `12345` as anything else;
//! the same app always gives the same bytes.

mod app;
pub mod cloud_run;
pub mod container_instances;
pub mod ecs;
pub mod fly;
pub mod google_setup;
pub mod kubernetes;

pub use app::{App, DeployError};

#[cfg(test)]
mod tests;
