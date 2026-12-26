//! Oracle Cloud's Container Instances: the JSON of one instance, for `oci
//! container-instances container-instance create --from-json`.
//!
//! Owns: that JSON. The compartment, the availability domain, the subnet and
//! the region belong to an account, not to an app, so they are flags of the
//! command and aren't written here.

use crate::{App, DeployError};

/// The most memory that one OCPU of the shape goes with.
const MAX_GB: u32 = 64;

/// One instance of `app` with one OCPU: the image, `PORT`, the memory in
/// whole GB, a health check that restarts the container, no root, no
/// capability and a read-only root file system. Oracle Cloud neither scales
/// it nor puts HTTPS in front. Refused when the app asks for more than 64 GB
/// or for at least two instances.
pub fn instance_json(app: &App) -> Result<String, DeployError> {
    let gb = app.memory_mb.div_ceil(1024);
    if gb > MAX_GB {
        return Err(DeployError::BadNumber("memory"));
    }
    if app.min > 1 {
        return Err(DeployError::BadNumber("instances"));
    }
    Ok(format!(
        r#"{{
  "displayName": "{name}",
  "shape": "CI.Standard.E4.Flex",
  "shapeConfig": {{"ocpus": 1, "memoryInGBs": {gb}}},
  "containerRestartPolicy": "ALWAYS",
  "containers": [
    {{
      "displayName": "{name}",
      "imageUrl": "{image}",
      "environmentVariables": {{"PORT": "{port}"}},
      "healthChecks": [
        {{
          "healthCheckType": "HTTP",
          "path": "{health}",
          "port": {port},
          "initialDelayInSeconds": 5,
          "intervalInSeconds": 15,
          "failureThreshold": 3,
          "failureAction": "KILL"
        }}
      ],
      "securityContext": {{
        "securityContextType": "LINUX",
        "runAsUser": 65534,
        "runAsGroup": 65534,
        "isNonRootUserCheckEnabled": true,
        "isRootFileSystemReadonly": true,
        "capabilities": {{"dropCapabilities": ["ALL"]}}
      }}
    }}
  ]
}}
"#,
        name = app.name,
        image = app.image,
        port = app.port,
        health = app.health,
    ))
}
