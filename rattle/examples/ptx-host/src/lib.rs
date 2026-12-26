// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0

//! Zero-dependency PTX emitter and cross-platform CUDA Driver API host runner
//! for Open Rattle issues #22 and #297.

pub mod cublas;
pub mod cuda_driver;
pub mod cudnn;
pub mod launch;
pub mod ptx;

#[cfg(test)]
mod tests;
